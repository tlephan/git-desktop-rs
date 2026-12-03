//! The `GIT_ASKPASS` trampoline (port of Desktop's `lib/trampoline`).
//!
//! When git needs a username or password it runs `GIT_ASKPASS <prompt>`. We
//! point that at our own executable (`--askpass`), but the secret is never
//! put in git's environment: the app runs a loopback server, and each git
//! invocation that carries credentials gets only a random one-time token and
//! the server's port. The helper sends the token and the prompt to the server
//! and prints the answer. The token stops working as soon as that git
//! process exits, so a hook or child process that copies git's environment
//! learns nothing it can use later, and the password never appears in an
//! environment block, crash dump or `ps e` listing.
//!
//! Credentials are tied to the origin (`scheme://host[:port]`) they were
//! entered for, and only username and password prompts for that origin are
//! answered: an `http://` remote, another port, a second remote, a submodule
//! or a redirect to another server gets an empty answer.

use crate::core::Credentials;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Environment variables set on git for the helper.
pub const ASKPASS_PORT_ENV: &str = "GIT_DESKTOP_ASKPASS_PORT";
pub const ASKPASS_TOKEN_ENV: &str = "GIT_DESKTOP_ASKPASS_TOKEN";

/// Longest request or answer accepted on the socket.
const MAX_MESSAGE: u64 = 16 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

type Sessions = Arc<Mutex<HashMap<String, Credentials>>>;

struct Server {
    port: u16,
    sessions: Sessions,
}

static SERVER: OnceLock<Option<Server>> = OnceLock::new();

fn server() -> Option<&'static Server> {
    SERVER
        .get_or_init(|| match start_server() {
            Ok(s) => Some(s),
            Err(e) => {
                log::error!("askpass: could not start the credential server: {e}");
                None
            }
        })
        .as_ref()
}

fn start_server() -> std::io::Result<Server> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let sessions: Sessions = Arc::default();
    let for_thread = sessions.clone();
    std::thread::Builder::new().name("askpass-server".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let sessions = for_thread.clone();
            // One short-lived thread per request so a client that never
            // writes can't hold up the others (reads also time out).
            let _ = std::thread::Builder::new().name("askpass-request".into()).spawn(move || {
                if let Err(e) = serve(stream, &sessions) {
                    log::debug!("askpass: request failed: {e}");
                }
            });
        }
    })?;
    Ok(Server { port, sessions })
}

/// Handle one helper request: `<token>\n<prompt>\n` → answer.
fn serve(stream: TcpStream, sessions: &Sessions) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut reader = BufReader::new((&stream).take(MAX_MESSAGE));
    let mut token = String::new();
    let mut prompt = String::new();
    reader.read_line(&mut token)?;
    reader.read_line(&mut prompt)?;
    let creds = sessions.lock().ok().and_then(|s| s.get(token.trim_end()).cloned());
    let answer = match creds {
        Some(c) => askpass_answer(prompt.trim_end_matches(['\r', '\n']), Some(&c.origin), Some(c.username), Some(c.password)),
        None => String::new(),
    };
    (&stream).write_all(answer.as_bytes())?;
    Ok(())
}

/// Credentials registered for one git invocation. Dropping it revokes the
/// token.
pub struct Session {
    port: u16,
    token: String,
}

impl Session {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(server) = server() {
            if let Ok(mut s) = server.sessions.lock() {
                s.remove(&self.token);
            }
        }
    }
}

/// Make `creds` available to one git invocation. `None` if the server could
/// not be started; git then runs without our credentials.
pub fn register(creds: Credentials) -> Option<Session> {
    let server = server()?;
    // Two v4 UUIDs from the OS CSPRNG: 244 random bits.
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    server.sessions.lock().ok()?.insert(token.clone(), creds);
    Some(Session { port: server.port, token })
}

/// The helper side: ask the app for the answer to `prompt`, using the port and
/// token from the environment. Any failure gives an empty answer, which makes
/// git fail authentication rather than hang.
pub fn request_answer(prompt: &str) -> String {
    let (Some(port), Ok(token)) = (
        std::env::var(ASKPASS_PORT_ENV).ok().and_then(|p| p.parse::<u16>().ok()),
        std::env::var(ASKPASS_TOKEN_ENV),
    ) else {
        return String::new();
    };
    let ask = || -> std::io::Result<String> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let prompt = prompt.replace(['\r', '\n'], " ");
        stream.write_all(format!("{}\n{prompt}\n", token.trim()).as_bytes())?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut answer = String::new();
        stream.take(MAX_MESSAGE).read_to_string(&mut answer)?;
        Ok(answer)
    };
    ask().unwrap_or_default()
}

/// The origin credentials are kept under and matched against:
/// `scheme://host[:port]`, lower-cased, without user info, and without the
/// port when it is the scheme's default. Only `http` and `https` URLs have
/// one; SSH, git:// and local remotes don't use these credentials.
pub fn credential_origin(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => "443",
        "http" => "80",
        _ => return None,
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host_port = &authority[authority.rfind('@').map(|i| i + 1).unwrap_or(0)..];
    let (host, port) = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        (&host_port[..=end], host_port[end + 1..].strip_prefix(':'))
    } else {
        match host_port.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host_port, None),
        }
    };
    if host.is_empty() || host == "[]" {
        return None;
    }
    let host = host.to_ascii_lowercase();
    match port.filter(|p| !p.is_empty() && *p != default_port) {
        Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => Some(format!("{scheme}://{host}:{p}")),
        Some(_) => None,
        None => Some(format!("{scheme}://{host}")),
    }
}

/// The origin of the URL in a git credential prompt, e.g.
/// `Password for 'https://user@example.com:8443': ` →
/// `https://example.com:8443`.
fn prompt_origin(prompt: &str) -> Option<String> {
    let start = prompt.find('\'')? + 1;
    let end = start + prompt[start..].find('\'')?;
    credential_origin(&prompt[start..end])
}

/// The answer to `prompt`. Only username and password prompts whose URL has
/// the origin `expected_origin` are answered; anything else (another scheme,
/// host or port, host key confirmations, passphrases) gets an empty answer,
/// which makes git fail authentication instead of leaking secrets.
pub fn askpass_answer(prompt: &str, expected_origin: Option<&str>, username: Option<String>, password: Option<String>) -> String {
    let origin_ok = match (prompt_origin(prompt), expected_origin.and_then(credential_origin)) {
        (Some(got), Some(want)) => got == want,
        _ => false,
    };
    if !origin_ok {
        return String::new();
    }
    let p = prompt.trim_start().to_ascii_lowercase();
    if p.starts_with("username") {
        username.unwrap_or_default()
    } else if p.starts_with("password") {
        password.unwrap_or_default()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(prompt: &str, origin: &str) -> String {
        askpass_answer(prompt, Some(origin), Some("me".into()), Some("secret".into()))
    }

    #[test]
    fn origin_normalises_urls() {
        assert_eq!(credential_origin("https://github.com/o/r.git").as_deref(), Some("https://github.com"));
        assert_eq!(credential_origin("HTTPS://U:T@GitHub.com:443/o/r").as_deref(), Some("https://github.com"));
        assert_eq!(credential_origin("http://host:80").as_deref(), Some("http://host"));
        assert_eq!(credential_origin("https://host:8443/x").as_deref(), Some("https://host:8443"));
        assert_eq!(credential_origin("https://[::1]:8443/x").as_deref(), Some("https://[::1]:8443"));
        assert_eq!(credential_origin("https://host?x=1").as_deref(), Some("https://host"));
        assert_eq!(credential_origin("git@github.com:o/r.git"), None);
        assert_eq!(credential_origin("ssh://git@github.com/o/r"), None);
        assert_eq!(credential_origin("https://host:abc/"), None);
        assert_eq!(credential_origin("https:///path"), None);
    }

    #[test]
    fn answers_only_matching_origin() {
        assert_eq!(answer("Username for 'https://github.com': ", "https://github.com"), "me");
        assert_eq!(answer("Password for 'https://me@GitHub.com': ", "https://github.com"), "secret");
        assert_eq!(answer("Password for 'https://me@github.com:443': ", "https://github.com"), "secret");
        // Another host, scheme or port.
        assert_eq!(answer("Password for 'https://me@evil.example': ", "https://github.com"), "");
        assert_eq!(answer("Password for 'http://me@github.com': ", "https://github.com"), "");
        assert_eq!(answer("Password for 'https://me@github.com:8443': ", "https://github.com"), "");
        // A look-alike user info part doesn't fool the parser.
        assert_eq!(answer("Password for 'https://github.com@evil.example': ", "https://github.com"), "");
        // Not a credential prompt.
        assert_eq!(answer("Are you sure you want to continue connecting (yes/no)? ", "https://github.com"), "");
        assert_eq!(askpass_answer("Password for 'https://github.com': ", None, None, Some("x".into())), "");
    }

    #[test]
    fn trampoline_round_trip_and_revocation() {
        let session = register(Credentials {
            username: "me".into(),
            password: "secret".into(),
            origin: "https://example.com".into(),
        })
        .expect("server starts");
        let ask = |token: &str, prompt: &str| -> String {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, session.port())).unwrap();
            s.write_all(format!("{token}\n{prompt}\n").as_bytes()).unwrap();
            s.shutdown(std::net::Shutdown::Write).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let token = session.token().to_string();
        assert_eq!(ask(&token, "Password for 'https://me@example.com': "), "secret");
        assert_eq!(ask(&token, "Password for 'https://me@other.example': "), "");
        assert_eq!(ask("wrong-token", "Password for 'https://me@example.com': "), "");
        let port = session.port();
        drop(session);
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.write_all(format!("{token}\nPassword for 'https://me@example.com': \n").as_bytes()).unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert_eq!(out, "", "token must stop working once the session is dropped");
    }
}
