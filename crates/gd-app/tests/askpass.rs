//! End-to-end check of the `GIT_ASKPASS` trampoline: run the real binary in
//! `--askpass` mode, the way git does, and make sure it gets its answer from
//! the in-process server through the one-time token, never from the
//! environment.

use gd_git::askpass::{register, ASKPASS_PORT_ENV, ASKPASS_TOKEN_ENV};
use gd_git::Credentials;
use std::process::Command;

fn run_helper(prompt: &str, port: u16, token: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_git-desktop-rs"))
        .arg("--askpass")
        .arg(prompt)
        .env(ASKPASS_PORT_ENV, port.to_string())
        .env(ASKPASS_TOKEN_ENV, token)
        .output()
        .expect("run askpass helper");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim_end_matches(['\r', '\n']).to_string()
}

#[test]
fn helper_answers_through_the_trampoline() {
    let session = register(Credentials {
        username: "me".into(),
        password: "s3cret".into(),
        origin: "https://git.example.com".into(),
    })
    .expect("askpass server starts");
    let (port, token) = (session.port(), session.token().to_string());

    assert_eq!(run_helper("Username for 'https://git.example.com': ", port, &token), "me");
    assert_eq!(run_helper("Password for 'https://me@git.example.com': ", port, &token), "s3cret");
    // Same host over plain HTTP, or another host: no answer.
    assert_eq!(run_helper("Password for 'http://me@git.example.com': ", port, &token), "");
    assert_eq!(run_helper("Password for 'https://me@evil.example': ", port, &token), "");
    // A wrong token gets nothing.
    assert_eq!(run_helper("Password for 'https://me@git.example.com': ", port, "0000"), "");

    // Once the git invocation is over the token is useless.
    drop(session);
    assert_eq!(run_helper("Password for 'https://me@git.example.com': ", port, &token), "");
}

/// `git credential fill` with no credential helpers asks `GIT_ASKPASS`, with
/// git's real prompt wording, exactly as a fetch would.
fn git_credential_fill(url_lines: &str, port: u16, token: &str) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .args(["-c", "credential.helper=", "credential", "fill"])
        .env("GIT_ASKPASS", env!("CARGO_BIN_EXE_git-desktop-rs"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env(ASKPASS_PORT_ENV, port.to_string())
        .env(ASKPASS_TOKEN_ENV, token)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run git");
    child.stdin.take().unwrap().write_all(url_lines.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).replace('\r', "")
}

#[test]
fn real_git_prompts_are_answered_only_for_the_origin() {
    let session = register(Credentials {
        username: "me".into(),
        password: "s3cret".into(),
        origin: "https://git.example.com".into(),
    })
    .expect("askpass server starts");
    let (port, token) = (session.port(), session.token().to_string());

    let ok = git_credential_fill("protocol=https\nhost=git.example.com\n\n", port, &token);
    assert!(ok.contains("username=me\n") && ok.contains("password=s3cret\n"), "{ok}");

    for other in ["protocol=http\nhost=git.example.com\n\n", "protocol=https\nhost=evil.example\n\n", "protocol=https\nhost=git.example.com:8443\n\n"] {
        let out = git_credential_fill(other, port, &token);
        assert!(!out.contains("s3cret") && !out.contains("username=me\n"), "{other:?} got {out}");
    }
}
