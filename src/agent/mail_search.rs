//! Read-only mail search for the assistant. The model may look, never change:
//! only a human action on a recorded proposal reaches a provider mutation.
use serde_json::{Value, json};

const MAX_MATCHES: usize = 100;
const MAX_SEARCH_ROWS: usize = 100;
const MAX_FOLDERS: usize = 8;
const MAX_QUERY: usize = 512;
const MAILBOXES: [&str; 8] = [
    "inbox", "unread", "starred", "sent", "drafts", "archive", "spam", "trash",
];

fn folder(value: &Value) -> Result<&'static str, &'static str> {
    match value.as_str().unwrap_or("") {
        "" => Ok("inbox"),
        name => MAILBOXES
            .into_iter()
            .find(|known| *known == name)
            .ok_or("agent_invalid_query"),
    }
}

fn query(value: &Value) -> Result<String, &'static str> {
    let text = value.as_str().unwrap_or("");
    if text.len() > MAX_QUERY {
        return Err("agent_invalid_query");
    }
    super::jobs::text(&json!(text)).map_err(|_| "agent_invalid_query")?;
    Ok(text.to_owned())
}

fn limit(value: &Value) -> Result<u64, &'static str> {
    match value {
        Value::Null => Ok(25),
        value => value
            .as_u64()
            .filter(|limit| (1..=MAX_SEARCH_ROWS as u64).contains(limit))
            .ok_or("agent_invalid_query"),
    }
}

/// Trim a listed row to what a person needs to recognise it. Bodies, addresses
/// and headers beyond the sender stay out of the model's context.
fn row(value: &Value) -> Value {
    let field = |name: &str| value[name].as_str().unwrap_or("").chars().take(200).collect::<String>();
    json!({
        "id": field("id"),
        "subject": field("subject"),
        "from": field("fromEmail").trim().is_empty()
            .then(|| value["from"]["email"].as_str().unwrap_or(""))
            .unwrap_or(&field("fromEmail")).chars().take(200).collect::<String>(),
        "date": field("date"),
    })
}

pub fn search_tool() -> Value {
    json!({"name":"search_mail","description":"Search the owner's mailbox read-only. Use it before proposing any action so the list matches what they asked for. Returns subjects, senders, dates and opaque message IDs. Results are limited; narrow the query or the folder when too much matches. A search never changes read state.",
        "inputSchema":{"type":"object","properties":{
            "query":{"type":"string","maxLength":512,"description":"Search text, e.g. an address, domain or words from the subject. Empty lists the folder."},
            "folder":{"type":"string","enum":MAILBOXES},
            "limit":{"type":"integer","minimum":1,"maximum":MAX_SEARCH_ROWS}},
            "additionalProperties":false},
        "annotations":{"readOnlyHint":true,"destructiveHint":false,"openWorldHint":false}})
}

pub fn validate_search(arguments: &Value) -> Result<Value, &'static str> {
    let object = arguments.as_object().ok_or("agent_invalid_query")?;
    if object
        .keys()
        .any(|key| !["query", "folder", "limit"].contains(&key.as_str()))
    {
        return Err("agent_invalid_query");
    }
    Ok(json!({
        "query": query(&arguments["query"])?,
        "folder": folder(&arguments["folder"])?,
        "limit": limit(&arguments["limit"])?,
    }))
}

/// Run the provider's own read path. Search is read-only, so a failed call is
/// reported to the model instead of ending the conversation.
pub async fn run(request: &Value) -> Result<Value, &'static str> {
    let params = json!({
        "mailbox": request["folder"],
        "query": request["query"],
        "limit": request["limit"],
    });
    let session = crate::backend::Session::default();
    session.dispatch("mail.list", &params).await
}

/// Rows the provider actually returned, in list order. The assistant may only
/// propose IDs from here, so a proposal always names messages a search showed.
pub fn rows(result: &Result<Value, &'static str>) -> Vec<Value> {
    result
        .as_ref()
        .ok()
        .and_then(|value| value["messages"].as_array())
        .map(|messages| {
            messages
                .iter()
                .filter(|listed| listed["id"].as_str().is_some_and(|id| !id.is_empty()))
                .take(MAX_MATCHES)
                .map(row)
                .collect()
        })
        .unwrap_or_default()
}

/// Read a listed result as bounded rows. A provider error is reported as text,
/// because an unreadable mailbox must not end the conversation.
pub fn search_result(result: &Result<Value, &'static str>) -> Value {
    let mut matches = Vec::new();
    let mut total = 0;
    if let Ok(value) = result {
        total = value["estimate"].as_u64().unwrap_or(0);
        if let Some(rows) = value["messages"].as_array() {
            for listed in rows.iter().take(MAX_MATCHES) {
                if listed["id"].as_str().is_some_and(|id| !id.is_empty()) {
                    matches.push(row(listed));
                }
            }
        }
    }
    let text = match result {
        Err(reason) => json!({"error":reason,"matches":[],"returned":0,"total":0}),
        Ok(_) => json!({
            "matches": matches,
            "returned": matches.len(),
            "total": total,
            "truncated": total as usize > matches.len(),
        }),
    };
    json!({"content":[{"type":"text","text":text.to_string()}]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_bounded_and_folders_are_known() {
        assert_eq!(
            validate_search(&json!({"query":"from:battle.net"})).unwrap(),
            json!({"query":"from:battle.net","folder":"inbox","limit":25})
        );
        assert_eq!(
            validate_search(&json!({"query":"","folder":"archive","limit":100})).unwrap()["folder"],
            "archive"
        );
        for bad in [
            json!({"query":"x","folder":"../../etc"}),
            json!({"query":"x","limit":0}),
            json!({"query":"x","limit":101}),
            json!({"query":"x","account":"other"}),
            json!({"query":"x".repeat(513)}),
            json!({"query":"bad\u{0}"}),
            json!([]),
        ] {
            assert!(validate_search(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn results_are_trimmed_and_errors_stay_speakable() {
        let listed = json!({"estimate":400,"messages":(0..150).map(|n| json!({
            "id":format!("{n}:INBOX"),"subject":"S","fromEmail":"noreply@battle.net",
            "date":"2026-11-09T10:00:00Z","body":"SECRET body","preview":"SECRET"
        })).collect::<Vec<_>>()});
        let out = search_result(&Ok(listed));
        let text = out["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["returned"], MAX_MATCHES);
        assert_eq!(parsed["total"], 400);
        assert_eq!(parsed["truncated"], true);
        assert!(!text.contains("SECRET"));
        assert_eq!(parsed["matches"][0]["from"], "noreply@battle.net");
        let failed = search_result(&Err("mail_offline"));
        let parsed: Value =
            serde_json::from_str(failed["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["error"], "mail_offline");
        assert_eq!(parsed["returned"], 0);
    }

    #[test]
    fn folder_list_matches_the_provider_names() {
        assert_eq!(MAX_FOLDERS, MAILBOXES.len());
    }
}
