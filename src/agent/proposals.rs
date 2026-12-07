//! A proposal is content, never routing or permission to edit/send mail.
use serde_json::{Value, json};

pub const MAX_PROPOSALS: usize = 16;
pub const MAX_BYTES: usize = 256 * 1024;
const MAX_HISTORY_BYTES: usize = 8 * 1024 * 1024;

pub fn envelope(value: &Value, account: &Value, draft: &Value) -> Result<(), &'static str> {
    let object = value.as_object().ok_or("agent_invalid_envelope")?;
    if &value["accountId"] != account || (!draft.is_null() && &value["draftKey"] != draft) {
        return Err("agent_context_owner_mismatch");
    }
    for key in [
        "from",
        "to",
        "cc",
        "bcc",
        "subject",
        "body",
        "replyTo",
        "threadId",
        "inReplyTo",
        "draftId",
        "accountId",
    ] {
        super::jobs::text(value.get(key).ok_or("agent_invalid_envelope")?)?;
    }
    for (key, value) in object {
        if key == "attachments" {
            if !value
                .as_array()
                .is_some_and(|a| a.len() <= 100 && a.iter().all(Value::is_object))
            {
                return Err("agent_invalid_envelope");
            }
        } else if [
            "from",
            "to",
            "cc",
            "bcc",
            "subject",
            "body",
            "replyTo",
            "threadId",
            "inReplyTo",
            "draftId",
            "accountId",
            "draftKey",
            "replyMessageId",
            "replyQuote",
        ]
        .contains(&key.as_str())
        {
            super::jobs::text(value)?;
        } else {
            return Err("agent_invalid_envelope");
        }
    }
    if !object.contains_key("attachments") {
        return Err("agent_invalid_envelope");
    }
    Ok(())
}

pub fn history(store: &super::storage::Store, id: &str) -> Result<Value, &'static str> {
    collect(store, id, true)
}

pub fn turn(store: &super::storage::Store, id: &str) -> Result<Value, &'static str> {
    collect(store, id, false)
}

fn collect(store: &super::storage::Store, id: &str, history: bool) -> Result<Value, &'static str> {
    let mut current = id.to_owned();
    let mut visited = Vec::new();
    let mut result = Vec::new();
    let mut budget = 0;
    while store.contains(&current)?
        && !visited.contains(&current)
        && (history || visited.is_empty())
    {
        visited.push(current.clone());
        let job = super::jobs::read_job(store, &current)?;
        let context = store
            .read_json(&current, "context.json", super::jobs::INPUT_LIMIT)?
            .ok_or("agent_context_missing")?;
        let proposals = store
            .read_json(&current, "proposals.json", MAX_BYTES)?
            .unwrap_or_else(|| json!([]));
        let list = proposals
            .as_array()
            .filter(|a| a.len() <= MAX_PROPOSALS)
            .ok_or("agent_invalid_proposal")?;
        // Traverse newest turns first, but reverse proposals within each turn
        // too: the final reversal must preserve tool invocation order.
        for (index, proposal) in list.iter().enumerate().rev() {
            match proposal["tool"].as_str().unwrap_or("propose_draft") {
                "propose_trash" => {
                    validate_trash(&json!({"ids":proposal["ids"]}))?;
                    validate_trash_rows(
                        &proposal["rows"],
                        &proposal["ids"].as_array().cloned().unwrap_or_default(),
                    )?;
                }
                _ => {
                    validate(&json!({"subject":proposal["subject"],"body":proposal["body"]}))?;
                }
            }
            if proposal["id"] != format!("{current}-{index}")
                || proposal["jobId"] != current
                || proposal["accountId"] != job["accountId"]
                || proposal["draftKey"] != job["draftKey"]
                || proposal["messageId"] != job["messageId"]
            {
                return Err("agent_invalid_proposal");
            }
            let mut item = proposal.clone();
            item["applicable"] = json!(job["resultReady"] == true);
            if item["tool"] != "propose_trash" {
                item["tool"] = json!("propose_draft");
            }
            if let Some(saved) = context.get("envelope") {
                envelope(saved, &job["accountId"], &context["draftKey"])?;
                item["envelope"] = saved.clone();
            }
            // The projection includes app-owned attachments, so account for the
            // complete item, not just the model's small subject/body record.
            budget += serde_json::to_vec(&item)
                .map_err(|_| "agent_invalid_proposal")?
                .len();
            if budget > MAX_HISTORY_BYTES {
                return Err("agent_proposal_limit");
            }
            result.push(item);
        }
        let Some(parent) = context["parent"].as_str() else {
            break;
        };
        current = parent.to_owned();
    }
    result.reverse();
    Ok(json!(result))
}

pub fn tool() -> Value {
    json!({"name":"propose_draft", "description":"Propose an email subject and the new reply body for the owner to review. This only creates a preview; it never changes the editor or sends mail. Answer questions normally and use this tool only when a draft is useful. Retain the supplied signature and reply subject unless asked otherwise. When replyDefaults.historyIncluded is true, do not reproduce quoted history: Omamail retains it separately and adds it when the owner applies or sends the reply. For existing drafts, preserve the supplied text unless asked otherwise.",
        "inputSchema":{"type":"object", "properties":{
            "subject":{"type":"string","maxLength":4096},
            "body":{"type":"string","maxLength":65536}},
            "required":["subject","body"], "additionalProperties":false},
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}})
}

pub const TRASH_LIMIT: usize = 200;

/// The rows a trash proposal may quote are the ones a search returned for this
/// turn: opaque ID, sender, subject and date only.
fn validate_trash_rows(rows: &Value, ids: &[Value]) -> Result<(), &'static str> {
    let rows = rows
        .as_array()
        .filter(|rows| rows.len() == ids.len())
        .ok_or("agent_proposal_unseen")?;
    for (row, id) in rows.iter().zip(ids) {
        if row.as_object().map(|row| row.len()).unwrap_or(0) != 4
            || row["id"] != *id
            || ["subject", "from", "date"]
                .iter()
                .any(|key| super::jobs::text(&row[*key]).is_err())
        {
            return Err("agent_invalid_proposal");
        }
        if row["subject"].as_str().unwrap_or("").chars().count() > 200
            || row["from"].as_str().unwrap_or("").chars().count() > 200
            || row["date"].as_str().unwrap_or("").chars().count() > 64
        {
            return Err("agent_invalid_proposal");
        }
    }
    Ok(())
}

/// Moving mail to the trash is reversible and stays a human decision: the tool
/// only records the exact IDs the search returned.
pub fn trash_tool() -> Value {
    json!({"name":"propose_trash","description":"Propose moving specific messages to the trash for the owner to review. Use it only after searching with search_mail and seeing the exact messages. This records a preview; nothing is moved until the owner presses the button. Never propose a whole folder or an empty list. Only the trash is available: no permanent deletion, no emptying the trash, no sending.",
        "inputSchema":{"type":"object","properties":{
            "ids":{"type":"array","minItems":1,"maxItems":TRASH_LIMIT,
                "items":{"type":"string","minLength":1,"maxLength":256}}},
            "required":["ids"],"additionalProperties":false},
        "annotations":{"readOnlyHint":false,"destructiveHint":true,"openWorldHint":false}})
}

pub fn validate_trash(arguments: &Value) -> Result<Value, &'static str> {
    let object = arguments.as_object().ok_or("agent_invalid_proposal")?;
    let ids = arguments["ids"]
        .as_array()
        .filter(|ids| (1..=TRASH_LIMIT).contains(&ids.len()) && object.len() == 1)
        .ok_or("agent_invalid_proposal")?;
    let mut unique = Vec::with_capacity(ids.len());
    for id in ids {
        let id = super::jobs::text(id)?;
        if id.is_empty()
            || id.len() > 256
            || id.chars().any(|c| c.is_whitespace())
            || !unique.iter().any(|known| known == id)
        {
            if id.is_empty() || id.len() > 256 || id.chars().any(|c| c.is_whitespace()) {
                return Err("agent_invalid_proposal");
            }
            unique.push(id.to_owned());
        }
    }
    Ok(json!({"operation":"trash","ids":unique}))
}

pub fn validate(arguments: &Value) -> Result<Value, &'static str> {
    let object = arguments.as_object().ok_or("agent_invalid_proposal")?;
    if object.len() != 2 || !object.contains_key("subject") || !object.contains_key("body") {
        return Err("agent_invalid_proposal");
    }
    let subject = super::jobs::text(&arguments["subject"])?;
    let body = super::jobs::text(&arguments["body"])?;
    if subject.len() > 4096
        || subject.chars().any(char::is_control)
        || body.len() > 65536
        || body.trim().is_empty()
    {
        return Err("agent_invalid_proposal");
    }
    Ok(json!({"subject":subject,"body":body}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_cannot_select_recipients_or_forge_headers() {
        for args in [
            json!({"subject":"Hello\r\nBcc: other@example.org","body":"text"}),
            json!({"subject":"Hello", "body":"text", "to":"other@example.org"}),
            json!({"subject":"Hello", "body":"text", "jobId":"other-job"}),
            json!({"subject":"Hello", "body":"bad\u{0}"}),
            json!({"subject":"Hello", "body":" "}),
        ] {
            assert!(validate(&args).is_err());
        }
        let valid =
            json!({"subject":"Re: مرحبا \\\"", "body":"Hello\r\n\r\nA quoted \\\"value\\\"."});
        assert_eq!(validate(&valid).unwrap(), valid);
    }
}
