use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use super::{BUFFER, Cancellation, Error, Key, METADATA_MAX, Result, invalid, utf8};

pub(super) trait Spool: Read + Write + Seek {
    fn clear(&mut self) -> io::Result<()>;
}

impl Spool for File {
    fn clear(&mut self) -> io::Result<()> {
        self.set_len(0)?;
        self.rewind()
    }
}

impl Spool for Cursor<Vec<u8>> {
    fn clear(&mut self) -> io::Result<()> {
        self.get_mut().clear();
        self.set_position(0);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub offset: u64,
    pub length: u64,
}

impl Span {
    fn end(self) -> Result<u64> {
        self.length
            .checked_sub(1)
            .and_then(|last| self.offset.checked_add(last))
            .ok_or_else(|| invalid("Invalid CDN byte range"))
    }
}

#[derive(Debug)]
pub(super) enum FetchError {
    Missing(u16),
    Untrusted(String),
    Failed(Error),
}

impl From<Error> for FetchError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl From<io::Error> for FetchError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.into())
    }
}

impl fmt::Display for FetchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(code) => write!(out, "HTTP {code}"),
            Self::Untrusted(message) => out.write_str(message),
            Self::Failed(error) => write!(out, "{error}"),
        }
    }
}

pub(super) trait Transport: Sync {
    fn get(
        &self,
        url: &str,
        out: &mut dyn Spool,
        limit: u64,
        span: Option<Span>,
        cancel: &Cancellation<'_>,
    ) -> std::result::Result<(), FetchError>;
}

pub(super) struct Curl;

impl Transport for Curl {
    fn get(
        &self,
        url: &str,
        out: &mut dyn Spool,
        limit: u64,
        span: Option<Span>,
        cancel: &Cancellation<'_>,
    ) -> std::result::Result<(), FetchError> {
        cancel.check()?;
        let limit = span.map_or(limit, |span| span.length);
        let mut headers = tempfile::NamedTempFile::new()?;
        let mut diagnostics = tempfile::tempfile()?;
        let mut curl = Command::new("curl");
        curl.args([
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-redirs",
            "10",
            "--globoff",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--disallow-username-in-url",
            "--connect-timeout",
            "30",
            "--speed-limit",
            "1",
            "--speed-time",
            "30",
            "--suppress-connect-headers",
            "--header",
            "Accept-Encoding: identity",
            "--max-filesize",
            &limit.to_string(),
            "--dump-header",
        ])
        .arg(headers.path());
        if let Some(span) = span {
            curl.args(["--range", &format!("{}-{}", span.offset, span.end()?)]);
        }
        let mut child = curl
            .args(["--", url])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(diagnostics.try_clone()?)
            .spawn()
            .map_err(|error| invalid(format!("Could not start curl: {error}")))?;
        let mut body = child.stdout.take().expect("curl stdout is piped");
        let received = copy_response(&mut body, out, limit, cancel);
        // Kill only our request. Reap it before returning, including on cancellation.
        if received.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let received = received?;
        cancel.check()?;
        let mut raw_headers = Vec::new();
        headers
            .as_file_mut()
            .take(METADATA_MAX as u64 + 1)
            .read_to_end(&mut raw_headers)?;
        if raw_headers.len() > METADATA_MAX {
            return Err(invalid("Oversized CDN response headers").into());
        }
        let response = Response::parse(&raw_headers);
        if !status.success() {
            if status.code() == Some(22)
                && let Ok(response) = &response
                && matches!(response.status, 403 | 404)
            {
                return Err(FetchError::Missing(response.status));
            }
            diagnostics.rewind()?;
            let mut detail = Vec::new();
            diagnostics.take(BUFFER as u64).read_to_end(&mut detail)?;
            let detail = String::from_utf8_lossy(&detail).trim().to_owned();
            let message = if detail.is_empty() {
                format!("curl exited with {status}")
            } else {
                detail
            };
            if status.code() == Some(60) {
                return Err(FetchError::Untrusted(message));
            }
            return Err(invalid(message).into());
        }
        response?.verify(received, limit, span)?;
        out.rewind()?;
        Ok(())
    }
}

fn copy_response(
    body: &mut (impl Read + AsRawFd),
    out: &mut dyn Spool,
    limit: u64,
    cancel: &Cancellation<'_>,
) -> Result<u64> {
    let mut bytes = [0; BUFFER];
    let mut received = 0;
    loop {
        cancel.check()?;
        let mut fd = libc::pollfd {
            fd: body.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // The live pipe owns the fd, and poll only borrows this one pollfd.
        let ready = unsafe { libc::poll(&mut fd, 1, 100) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error.into());
            }
        } else if ready > 0 {
            let read = body.read(&mut bytes)?;
            if read == 0 {
                return Ok(received);
            }
            received += read as u64;
            if received > limit {
                return Err(invalid("CDN response exceeded its size limit"));
            }
            out.write_all(&bytes[..read])?;
        }
    }
}

struct Response {
    status: u16,
    fields: HashMap<String, String>,
}

impl Response {
    fn parse(raw: &[u8]) -> Result<Self> {
        let raw = String::from_utf8_lossy(raw);
        let response = raw
            .rsplit("\r\n\r\n")
            .find(|part| part.starts_with("HTTP/"))
            .ok_or_else(|| invalid("Missing CDN HTTP response"))?;
        let mut lines = response.lines();
        let status = lines
            .next()
            .and_then(|line| line.split_ascii_whitespace().nth(1))
            .and_then(|status| status.parse().ok())
            .ok_or_else(|| invalid("Invalid CDN HTTP status"))?;
        let mut fields = HashMap::new();
        for line in lines {
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| invalid("Invalid CDN HTTP header"))?;
            let name = name.to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "content-length" | "content-encoding" | "content-range"
            ) && fields.insert(name, value.trim().to_owned()).is_some()
            {
                return Err(invalid("Duplicate CDN response header"));
            }
        }
        Ok(Self { status, fields })
    }

    fn verify(&self, received: u64, limit: u64, span: Option<Span>) -> Result<()> {
        if self
            .fields
            .get("content-encoding")
            .is_some_and(|value| !value.eq_ignore_ascii_case("identity"))
        {
            return Err(invalid("Unexpected HTTP content encoding"));
        }
        if let Some(span) = span {
            let end = span.end()?;
            let range = self.fields.get("content-range").and_then(|value| {
                let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
                let (first, last) = range.split_once('-')?;
                Some((decimal(first)?, decimal(last)?, decimal(total)?))
            });
            if self.status != 206
                || range.is_none_or(|(first, last, total)| {
                    first != span.offset || last != end || total <= end
                })
                || received != span.length
            {
                return Err(invalid(format!(
                    "CDN did not return the requested range {}-{end}",
                    span.offset
                )));
            }
        } else if self.status != 200 {
            return Err(invalid(format!("Unexpected HTTP {}", self.status)));
        }
        if let Some(length) = self.fields.get("content-length")
            && decimal(length).is_none_or(|length| length > limit || length != received)
        {
            return Err(invalid("Invalid or oversized CDN Content-Length"));
        }
        Ok(())
    }
}

fn decimal(value: &str) -> Option<u64> {
    if value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub(super) fn version_number(version: &str) -> Option<[u64; 4]> {
    let mut parts = version.split('.');
    let mut numbers = [0; 4];
    for number in &mut numbers {
        let part = parts.next()?;
        if part.len() > 10 {
            return None;
        }
        *number = decimal(part)?;
    }
    parts.next().is_none().then_some(numbers)
}

pub(super) struct Build {
    pub region: String,
    pub version: String,
    pub build: Key,
    pub cdn: Key,
    pub keyring: Option<Key>,
    pub path: String,
    pub hosts: String,
    pub servers: String,
    mirrors: Vec<String>,
}

fn psv<'a>(data: &'a [u8], column: &str, region: &str) -> Result<HashMap<&'a str, &'a str>> {
    let mut lines = utf8(data)?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    if let Some(head) = lines.next() {
        let columns: Vec<_> = head
            .split('|')
            .map(|field| field.split('!').next().unwrap())
            .collect();
        for line in lines {
            let row: HashMap<_, _> = columns
                .iter()
                .copied()
                .zip(line.split('|').map(str::trim))
                .collect();
            if row.get(column) == Some(&region) {
                return Ok(row);
            }
        }
    }
    Err(invalid(format!(
        "No {region} row in Blizzard's {column} table"
    )))
}

fn build(region: &str, versions: &[u8], cdns: &[u8]) -> Result<Build> {
    let versions = psv(versions, "Region", region)?;
    let cdns = psv(cdns, "Name", region)?;
    let field = |table: &HashMap<_, _>, name| table.get(name).copied().unwrap_or("");
    let version = versions
        .get("VersionsName")
        .copied()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| field(&versions, "VersionName"));
    if version_number(version).is_none() {
        return Err(invalid("Invalid wowf version"));
    }
    let build = Key::parse(field(&versions, "BuildConfig"), "build config key")?;
    let cdn = Key::parse(field(&versions, "CDNConfig"), "CDN config key")?;
    let keyring = match field(&versions, "KeyRing") {
        "" => None,
        key => Some(Key::parse(key, "keyring")?),
    };
    let path = field(&cdns, "Path").trim_matches('/');
    if path.split('/').any(|part| {
        part.is_empty()
            || !part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    }) {
        return Err(invalid("Invalid CDN path"));
    }
    let hosts: Vec<_> = field(&cdns, "Hosts").split_whitespace().collect();
    let servers: Vec<_> = field(&cdns, "Servers").split_whitespace().collect();
    let mut mirrors = Vec::new();
    for hostname in servers
        .iter()
        .filter_map(|server| {
            let (scheme, address) = server.split_once("://")?;
            scheme
                .eq_ignore_ascii_case("https")
                .then(|| address.split(['/', '?', '#']).next().unwrap_or(""))
        })
        .chain(hosts.iter().copied())
    {
        let mut host = hostname.to_ascii_lowercase();
        if host == "level3.blizzard.com" {
            host = "level3.ssl.blizzard.com".to_owned();
        }
        if host.is_empty()
            || !host.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')
            })
        {
            return Err(invalid("Invalid or missing HTTPS CDN hosts"));
        }
        if !mirrors.contains(&host) {
            mirrors.push(host);
        }
    }
    if mirrors.is_empty() {
        return Err(invalid("Invalid or missing HTTPS CDN hosts"));
    }
    let hosts = if hosts.is_empty() {
        mirrors.join(" ")
    } else {
        hosts.join(" ")
    };
    let servers = if servers.is_empty() {
        mirrors
            .iter()
            .map(|host| format!("https://{host}/?maxhosts=4"))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        servers.join(" ")
    };
    Ok(Build {
        region: region.to_owned(),
        version: version.to_owned(),
        build,
        cdn,
        keyring,
        path: path.to_owned(),
        hosts,
        servers,
        mirrors,
    })
}

pub(super) fn target(
    transport: &dyn Transport,
    region: &str,
    cancel: &Cancellation<'_>,
) -> Result<Build> {
    let mut errors = Vec::new();
    let china = (region == "cn").then_some("cn.version.battlenet.com.cn");
    for host in china
        .into_iter()
        .chain(["us.version.battle.net", "eu.version.battle.net"])
    {
        cancel.check()?;
        let base = format!("https://{host}/v2/products/wowf");
        let result = (|| {
            let mut versions = Cursor::new(Vec::new());
            transport.get(
                &format!("{base}/versions"),
                &mut versions,
                METADATA_MAX as u64,
                None,
                cancel,
            )?;
            let mut cdns = Cursor::new(Vec::new());
            transport.get(
                &format!("{base}/cdns"),
                &mut cdns,
                METADATA_MAX as u64,
                None,
                cancel,
            )?;
            Ok(build(region, versions.get_ref(), cdns.get_ref())?)
        })();
        cancel.check()?;
        match result {
            Ok(build) => return Ok(build),
            Err(FetchError::Failed(Error::Cancelled)) => return Err(Error::Cancelled),
            Err(error) => errors.push(format!("{base}: {error}")),
        }
    }
    Err(invalid(format!(
        "Could not get the Blizzard wowf build for {region}: {}",
        errors.join("; ")
    )))
}

pub(super) struct Cdn<'a> {
    pub cancel: &'a Cancellation<'a>,
    transport: &'a dyn Transport,
    bases: Vec<String>,
    untrusted: Mutex<HashMap<usize, String>>,
}

impl<'a> Cdn<'a> {
    pub fn new(transport: &'a dyn Transport, build: &Build, cancel: &'a Cancellation<'a>) -> Self {
        let bases = build
            .mirrors
            .iter()
            .map(|host| format!("https://{host}/{}", build.path))
            .collect();
        Self {
            cancel,
            transport,
            bases,
            untrusted: Mutex::new(HashMap::new()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fetch(
        &self,
        kind: &str,
        key: &str,
        out: &mut dyn Spool,
        limit: u64,
        span: Option<Span>,
        optional: bool,
        mut verify: impl FnMut(&mut dyn Spool) -> Result<()>,
    ) -> Result<bool> {
        let mut errors = Vec::new();
        let mut tls_errors = Vec::new();
        let mut missing = false;
        for (index, base) in self.bases.iter().enumerate() {
            self.cancel.check()?;
            if let Some(error) = self.untrusted.lock().unwrap().get(&index) {
                tls_errors.push(error.clone());
                continue;
            }
            out.clear()?;
            let url = format!("{base}/{kind}/{}/{}/{key}", &key[..2], &key[2..4]);
            let result = self
                .transport
                .get(&url, out, limit, span, self.cancel)
                .and_then(|()| {
                    self.cancel.check()?;
                    verify(out)?;
                    out.rewind()?;
                    Ok(())
                });
            match result {
                Ok(()) => return Ok(true),
                Err(FetchError::Missing(_)) => missing = true,
                Err(FetchError::Untrusted(error)) => {
                    let failure = format!("{base}: {error}");
                    tls_errors.push(failure.clone());
                    self.untrusted.lock().unwrap().insert(index, failure);
                }
                Err(FetchError::Failed(Error::Cancelled)) => return Err(Error::Cancelled),
                Err(error) => errors.push(format!("{base}: {error}")),
            }
        }
        if !errors.is_empty() || !missing {
            errors.extend(tls_errors);
            return Err(invalid(format!(
                "Could not download {kind}/{key}: {}",
                errors.join("; ")
            )));
        }
        if optional {
            return Ok(false);
        }
        Err(invalid(format!(
            "Blizzard CDN is missing {kind}/{key} (HTTP 403/404)"
        )))
    }

    pub fn bytes(
        &self,
        kind: &str,
        key: &str,
        limit: u64,
        span: Option<Span>,
        verify: impl FnMut(&mut dyn Spool) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let mut out = Cursor::new(Vec::new());
        self.fetch(kind, key, &mut out, limit, span, false, verify)?;
        Ok(out.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::{Response, Span};

    #[test]
    fn ranged_response_requires_exact_status_headers_and_length() {
        let span = Some(Span {
            offset: 15,
            length: 3,
        });
        let valid = b"HTTP/2 302\r\nlocation: https://mirror.test/\r\n\r\nHTTP/2 206\r\nContent-Range: bytes 15-17/18\r\nContent-Length: 3\r\n\r\n";
        let valid = Response::parse(valid).unwrap();
        valid.verify(3, 3, span).unwrap();
        assert!(valid.verify(2, 3, span).is_err());
        for raw in [
            "HTTP/2 200\r\nContent-Range: bytes 15-17/18",
            "HTTP/2 206\r\nContent-Range: bytes 16-18/19",
            "HTTP/2 206\r\nContent-Range: bytes 15-17/17",
            "HTTP/2 206\r\nContent-Range: bytes 15-17/18\r\nContent-Encoding: gzip",
            "HTTP/2 206\r\nContent-Range: bytes 15-17/18\r\nContent-Length: 3\r\nContent-Length: 3",
        ] {
            assert!(
                Response::parse(raw.as_bytes())
                    .and_then(|response| response.verify(3, 3, span))
                    .is_err()
            );
        }
    }
}
