//! GET over HTTPS for the update check (updates.rs), by the system's own program: the host has no TLS library. Windows has
//! curl; a Linux desktop has curl or wget. macOS asks through its own library (macos_shim.m).
use anyhow::{bail, Context, Result};
use std::io::Read;
use std::process::{Command, Stdio};

/// More than an answer about one release ever is.
const MOST: u64 = 1 << 20;

/// What curl printed: the text, and on a line of its own after it the status (0: no answer).
fn curl_answer(out: &str) -> Result<(u16, String)> {
    let (text, status) = out.rsplit_once('\n').context("no status")?;
    match status.trim().parse() {
        Ok(s) if s > 0 => Ok((s, text.to_string())),
        _ => bail!("no status"),
    }
}

/// The status in the headers wget shows, the last one after redirects. Their form differs between wget 1 and 2.
#[cfg_attr(windows, allow(dead_code))]
fn wget_status(shown: &str) -> Option<u16> {
    let status = |l: &str| l.trim_start().strip_prefix("HTTP/")?.split_whitespace().nth(1)?.parse().ok();
    shown.lines().filter_map(status).last()
}

/// Runs it to its end: how it ended, what it printed and what it said on the side. None: there is no such program.
fn run(mut c: Command) -> Result<Option<(bool, String, String)>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: the host has no console, and curl would open one
    }
    let mut child = match c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("cannot start it"),
    };
    let (out, err) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
    let side = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err.take(MOST).read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let mut b = Vec::new();
    out.take(MOST).read_to_end(&mut b)?; // one that has more to say ends by itself: nobody reads it
    let ok = child.wait()?.success();
    Ok(Some((ok, String::from_utf8_lossy(&b).into_owned(), side.join().unwrap_or_default())))
}

/// The status and the text; waits up to 20 s. `agent`: how the program calls itself, all that it says.
pub fn fetch(url: &str, agent: &str) -> Result<(u16, String)> {
    #[cfg(windows)]
    let curl = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32\\curl.exe");
    #[cfg(not(windows))]
    let curl = "curl";
    let mut c = Command::new(curl);
    // -q: not with the user's own settings for curl
    c.args(["-q", "-sSL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "20", "-A", agent, "-w", "\n%{http_code}", url]);
    if let Some((ok, out, said)) = run(c).context("curl")? {
        if !ok {
            bail!("{}", said.lines().last().unwrap_or("curl failed").trim());
        }
        return curl_answer(&out).context("curl");
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("wget");
        c.env("LC_ALL", "C").args(["-nv", "-S", "-O", "-", "-T", "20", "-t", "1", "-U", agent, url]);
        if let Some((ok, out, said)) = run(c).context("wget")? {
            // it fails with a 404 too, which is an answer
            return match wget_status(&said) {
                Some(s) => Ok((s, out)),
                None if ok => Ok((200, out)),
                None => bail!("{}", said.lines().last().unwrap_or("wget failed").trim()),
            };
        }
    }
    bail!("there is no curl")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curls_status_is_on_the_last_line() {
        assert_eq!(curl_answer("{\n\"a\":1}\n200").unwrap(), (200, "{\n\"a\":1}".into()));
        assert_eq!(curl_answer("\n404").unwrap(), (404, String::new()));
        assert!(curl_answer("\n000").is_err() && curl_answer("").is_err());
    }

    #[test]
    fn wgets_status_is_the_last_ones_after_redirects() {
        let said = "  HTTP/1.1 301 Moved Permanently\n  Location: https://x\n  HTTP/1.1 404 Not Found\n  Server: github.com\nhttps://x:\n2026-12-25 ERROR 404: Not Found.";
        assert_eq!(wget_status(said), Some(404));
        assert_eq!(wget_status("HTTP/2 200\n"), Some(200));
        assert_eq!(wget_status("wget: unable to resolve host address"), None);
    }

    /// Goes to the network: `cargo test the_systems_program -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_systems_program_asks_github() {
        let (status, body) = fetch("https://api.github.com/repos/BurntSushi/ripgrep/releases/latest", "ShowMyScreen").unwrap();
        assert!(status == 200 && body.contains("\"tag_name\""), "{status} {body:.200}");
        assert_eq!(fetch("https://api.github.com/repos/Jlucblu/no-such-project/releases/latest", "ShowMyScreen").unwrap().0, 404);
        for bad in ["https://no-such-host.invalid/", "http://github.com/"] {
            println!("{bad}: {:#}", fetch(bad, "ShowMyScreen").unwrap_err());
        }
    }
}
