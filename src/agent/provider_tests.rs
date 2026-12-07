use super::*;

const ID: &str = "11111111111111111111111111111111";

#[test]
fn native_sessions_are_validated_for_their_provider() {
    let uuid = "11111111-2222-3333-4444-555555555555";
    assert!(Provider::Codex.session(uuid));
    assert!(Provider::Claude.session(uuid));
    assert!(Provider::Pi.session(uuid));
    assert!(!Provider::OpenCode.session(uuid));
    assert!(Provider::OpenCode.session("ses_f13832da5ffe1XDBt4dxwJ0DeM"));
    for id in [
        "",
        "ses_",
        "ses_../evil",
        "ses_\n",
        "--last",
        "ses_$(touch)",
    ] {
        for provider in [
            Provider::Claude,
            Provider::Codex,
            Provider::OpenCode,
            Provider::Pi,
        ] {
            assert!(!provider.session(id), "{id}");
        }
    }
    assert_eq!(Provider::of_job(&json!({})).unwrap(), Provider::Claude);
    assert!(Provider::of_job(&json!({"provider":"shell"})).is_err());
    assert_eq!(
        Provider::of_job(&json!({"provider":"pi"})).unwrap(),
        Provider::Pi
    );
}

#[test]
fn model_arguments_cannot_be_options_or_shell_input() {
    for model in [
        "",
        "provider/model#variant",
        "gpt-5.4",
        "sonnet",
        "local/model:tag",
        "a",
    ] {
        assert!(validate_model(model).is_ok());
    }
    for model in [
        "--auto",
        "a b",
        "x\n",
        "x\r",
        "x\0",
        "$(touch p)",
        "x\"",
        "x\\",
        "модель",
    ] {
        assert!(validate_model(model).is_err(), "{model}");
    }
    assert!(validate_model(&"x".repeat(201)).is_err());
}

#[test]
fn commands_use_stdin_exact_continuations_and_noninteractive_permissions() {
    for provider in [Provider::Claude, Provider::Codex, Provider::Pi] {
        let resume = if provider == Provider::OpenCode {
            "ses_test"
        } else {
            "11111111-2222-3333-4444-555555555555"
        };
        let command = provider
            .command(Path::new("/private"), resume, "chosen-model", ID)
            .unwrap();
        let args = command
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            Path::new(command.get_program()).file_name().unwrap(),
            provider.name()
        );
        assert_eq!(
            args[args.iter().position(|s| *s == "--model").unwrap() + 1],
            "chosen-model"
        );
        assert!(args.contains(&resume));
        assert!(!args.contains(&"--last"));
        match provider {
            Provider::Claude => {
                assert!(args.contains(&"--resume"));
                assert!(!args.contains(&"--fork-session"));
                assert!(args.contains(&"dontAsk"));
            }
            Provider::OpenCode => unreachable!("OpenCode uses its owned broker"),
            Provider::Pi => {
                assert!(args.contains(&"--mode"));
                assert!(args.contains(&"json"));
                assert!(args.contains(&"--session"));
                assert!(!args.contains(&"resume"));
            }
            Provider::Codex => {
                assert!(args.contains(&"resume"));
                assert!(!args.contains(&"fork"));
                assert!(args.contains(&"read-only"));
                assert!(args.contains(&"approval_policy=\"never\""));
                assert!(args.contains(&"-"));
            }
        }
        assert!(
            provider
                .command(Path::new("/private"), "../../evil", "", ID)
                .is_err()
        );
        let default = provider
            .command(Path::new("/private"), "", "", ID)
            .unwrap();
        assert!(!default.get_args().any(|arg| arg == "--model"));
    }
    assert_eq!(
        Provider::OpenCode
            .command(Path::new("/private"), "", "", ID)
            .unwrap_err(),
        "agent_server_required"
    );
}

#[test]
fn pi_keeps_one_content_only_tool_and_no_workspace_resources() {
    let base = std::env::temp_dir().join(format!("omamail-pi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let command = Provider::Pi
        .isolated_command(
            &base,
            "11111111-2222-3333-4444-555555555555",
            "pool-deepseek-v4.1-flash",
            ID,
            ID,
            true,
        )
        .unwrap();
    let args = command
        .get_args()
        .map(|s| s.to_str().unwrap())
        .collect::<Vec<_>>();
    for required in [
        "--mode",
        "--session",
        "--no-tools",
        "--no-skills",
        "--no-prompt-templates",
        "--no-context-files",
        "--no-approve",
        "--tools",
        "mcp__omamail__*",
    ] {
        assert!(args.contains(&required), "{required}");
    }
    // Exactly one MCP server, whose job identity comes from this launch.
    let config = std::fs::read(base.join(ID).join("pi-state").join("agent/mcp.json")).unwrap();
    let config: serde_json::Value = serde_json::from_slice(&config).unwrap();
    assert_eq!(config["mcpServers"].as_object().unwrap().len(), 1);
    assert_eq!(config["mcpServers"]["omamail"]["args"], json!(["agent-mcp", ID]));
    assert_eq!(config["mcpServers"]["omamail"]["exposure"], "direct");
    assert_eq!(
        command.get_current_dir().unwrap(),
        base.join(ID).join("pi-state")
    );
    // The conversation's own session directory, never a shared one.
    assert!(command
        .get_envs()
        .any(|(key, value)| key == "PI_CODING_AGENT_DIR"
            && value == Some(base.join(ID).join("pi-state").join("agent").as_os_str())));
    std::fs::remove_dir_all(&base).unwrap();
}
