//! Sending email: password-reset and sign-in codes, and notices that a
//! password or two-factor setting changed. Our own mail server over SMTP
//! (deploy/mail, Stalwart), Amazon SES or Resend over their HTTP APIs, or
//! nothing: without a key, features that need email say so instead of
//! pretending.

use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::json;

#[async_trait]
pub trait Mailer: Send + Sync {
    /// Whether mail can be sent at all.
    fn ready(&self) -> bool;
    async fn send(&self, to: &str, subject: &str, text: &str) -> Result<(), String>;
    /// The same, shown as from `brand` at the one sending address. Resend and
    /// SES keep their configured name.
    async fn send_as(
        &self,
        _brand: &str,
        to: &str,
        subject: &str,
        text: &str,
    ) -> Result<(), String> {
        self.send(to, subject, text).await
    }
}

/// No email configured.
pub struct NoMail;

#[async_trait]
impl Mailer for NoMail {
    fn ready(&self) -> bool {
        false
    }
    async fn send(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err("email is not set up on this server".into())
    }
}

pub struct Resend {
    key: String,
    from: String,
    http: reqwest::Client,
}

impl Resend {
    pub fn new(key: String, from: String) -> Self {
        Self {
            key,
            from,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .expect("http client"),
        }
    }
}

#[async_trait]
impl Mailer for Resend {
    fn ready(&self) -> bool {
        true
    }
    async fn send(&self, to: &str, subject: &str, text: &str) -> Result<(), String> {
        let r = self
            .http
            .post("https://api.resend.com/emails")
            .bearer_auth(&self.key)
            .json(&json!({"from": self.from, "to": [to], "subject": subject, "text": text}))
            .send()
            .await
            .map_err(|e| format!("mail: {e}"))?;
        if r.status().is_success() {
            Ok(())
        } else {
            // The status only: the body can echo the recipient.
            Err(format!("mail: provider answered {}", r.status()))
        }
    }
}

/// How the SMTP connection is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpSecurity {
    /// Plain text. Only for a server on the same private Docker network
    /// (gd-mail on the `coolify` network), never across the internet.
    None,
    /// STARTTLS required, certificate verified.
    StartTls,
    /// TLS from the first byte (port 465), certificate verified.
    Tls,
}

impl SmtpSecurity {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "none" => Ok(Self::None),
            "starttls" => Ok(Self::StartTls),
            "tls" => Ok(Self::Tls),
            other => Err(format!(
                "smtp_security must be none, starttls or tls, not {other}"
            )),
        }
    }
}

/// Where and how to submit mail over SMTP.
#[derive(Debug, Clone)]
pub struct SmtpSettings {
    pub host: String,
    pub port: u16,
    pub security: SmtpSecurity,
    /// Login and password; both or neither.
    pub credentials: Option<(String, String)>,
    /// The From header, e.g. "Talyon <no-reply@info.example.com>".
    pub from: String,
    /// The envelope sender (MAIL FROM), where bounces go. None: the From address.
    pub return_path: Option<String>,
    /// The name this client gives in EHLO.
    pub helo: String,
    pub timeout: std::time::Duration,
}

/// Our own mail server over SMTP submission (deploy/mail). The server signs
/// with DKIM, queues and retries; the hub only hands the message over.
pub struct Smtp {
    transport: lettre::AsyncSmtpTransport<lettre::Tokio1Executor>,
    from: lettre::message::Mailbox,
    return_path: Option<lettre::Address>,
    describe: String,
}

impl Smtp {
    pub fn new(s: SmtpSettings) -> Result<Self, String> {
        use lettre::transport::smtp::client::{Tls, TlsParameters};
        use lettre::transport::smtp::extension::ClientId;
        let from: lettre::message::Mailbox = s
            .from
            .parse()
            .map_err(|e| format!("mail: from {:?} is not an address: {e}", s.from))?;
        let return_path = match &s.return_path {
            Some(r) => Some(
                r.parse::<lettre::Address>()
                    .map_err(|e| format!("mail: return path {r:?} is not an address: {e}"))?,
            ),
            None => None,
        };
        let tls = match s.security {
            SmtpSecurity::None => Tls::None,
            SmtpSecurity::StartTls => Tls::Required(
                TlsParameters::new(s.host.clone()).map_err(|e| format!("mail: tls: {e}"))?,
            ),
            SmtpSecurity::Tls => Tls::Wrapper(
                TlsParameters::new(s.host.clone()).map_err(|e| format!("mail: tls: {e}"))?,
            ),
        };
        let mut b =
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(&s.host)
                .port(s.port)
                .tls(tls)
                .hello_name(ClientId::Domain(s.helo.clone()))
                .timeout(Some(s.timeout));
        if let Some((user, pass)) = &s.credentials {
            b = b.credentials(lettre::transport::smtp::authentication::Credentials::new(
                user.clone(),
                pass.clone(),
            ));
        }
        let describe = format!("{}:{} ({:?})", s.host, s.port, s.security);
        Ok(Self {
            transport: b.build(),
            from,
            return_path,
            describe,
        })
    }

    /// Connects, says EHLO, logs in and quits, sending no message: proves
    /// the host, the port, the protection and the password.
    pub async fn check(&self) -> Result<String, String> {
        match self.transport.test_connection().await {
            Ok(true) => Ok(format!(
                "SMTP server {} accepted the connection and the login; nothing was sent",
                self.describe
            )),
            Ok(false) => Err(format!("SMTP server {} did not answer NOOP", self.describe)),
            Err(e) => Err(format!("SMTP server {}: {}", self.describe, smtp_error(&e))),
        }
    }

    /// The whole message, as handed to the server. Public for tests.
    pub fn build(&self, to: &str, subject: &str, text: &str) -> Result<lettre::Message, String> {
        self.build_as(None, to, subject, text)
    }

    /// The message with the sender shown as `name`; the address stays ours.
    pub fn build_as(
        &self,
        name: Option<&str>,
        to: &str,
        subject: &str,
        text: &str,
    ) -> Result<lettre::Message, String> {
        use lettre::message::header::ContentType;
        let to_box: lettre::message::Mailbox = to
            .parse()
            .map_err(|_| "mail: the recipient is not an address".to_string())?;
        // Submission servers do not add a Message-ID (Stalwart adds one only
        // on port 25), and receivers mark mail without one as spam.
        let domain = self.from.email.domain().to_string();
        let mut b = lettre::Message::builder()
            .from(match name.map(str::trim) {
                Some(n) if !n.is_empty() && !n.contains(char::is_control) => {
                    lettre::message::Mailbox::new(Some(n.to_string()), self.from.email.clone())
                }
                _ => self.from.clone(),
            })
            .to(to_box.clone())
            .subject(subject)
            .message_id(Some(format!(
                "<{}@{domain}>",
                uuid::Uuid::new_v4().simple()
            )))
            .header(ContentType::TEXT_PLAIN);
        if let Some(rp) = &self.return_path {
            let env = lettre::address::Envelope::new(Some(rp.clone()), vec![to_box.email.clone()])
                .map_err(|e| format!("mail: envelope: {e}"))?;
            b = b.envelope(env);
        }
        b.body(text.to_string())
            .map_err(|e| format!("mail: message: {e}"))
    }
}

/// The SMTP settings from [mail], with the password read from its file.
pub fn smtp_settings(
    cfg: &crate::config::Config,
    m: &crate::config::MailConfig,
) -> Result<SmtpSettings, String> {
    let credentials = if m.smtp_user.trim().is_empty() {
        None
    } else {
        let path = cfg.secret(&m.smtp_password_file);
        let pass = std::fs::read_to_string(&path)
            .map_err(|_| format!("mail is configured but {} is missing", path.display()))?;
        let pass = pass.trim().to_string();
        if pass.is_empty() {
            return Err(format!("{} is empty", path.display()));
        }
        Some((m.smtp_user.trim().to_string(), pass))
    };
    let return_path = Some(m.smtp_return_path.trim().to_string()).filter(|r| !r.is_empty());
    Ok(SmtpSettings {
        host: m.smtp_host.clone(),
        port: m.smtp_port,
        security: SmtpSecurity::parse(&m.smtp_security)?,
        credentials,
        from: m.from.clone(),
        return_path,
        helo: m.smtp_helo.clone(),
        timeout: std::time::Duration::from_secs(15),
    })
}

/// An SMTP failure without the server's text, which can echo the recipient.
fn smtp_error(e: &lettre::transport::smtp::Error) -> String {
    if let Some(code) = e.status() {
        let kind = if e.is_permanent() {
            "refused"
        } else {
            "deferred"
        };
        format!("{kind} with {code}")
    } else if e.is_timeout() {
        "timed out".into()
    } else if e.is_tls() {
        "TLS failed".into()
    } else {
        // Connection and protocol errors: no recipient in these.
        let s = e.to_string();
        if s.contains('@') {
            "connection or protocol error".into()
        } else {
            s
        }
    }
}

#[async_trait]
impl Mailer for Smtp {
    fn ready(&self) -> bool {
        true
    }
    async fn send(&self, to: &str, subject: &str, text: &str) -> Result<(), String> {
        use lettre::AsyncTransport;
        let msg = self.build(to, subject, text)?;
        self.transport
            .send(msg)
            .await
            .map(|_| ())
            .map_err(|e| format!("mail: {}", smtp_error(&e)))
    }
    async fn send_as(
        &self,
        brand: &str,
        to: &str,
        subject: &str,
        text: &str,
    ) -> Result<(), String> {
        use lettre::AsyncTransport;
        let msg = self.build_as(Some(brand), to, subject, text)?;
        self.transport
            .send(msg)
            .await
            .map(|_| ())
            .map_err(|e| format!("mail: {}", smtp_error(&e)))
    }
}

/// Amazon SES (API v2), signed with AWS Signature Version 4.
pub struct Ses {
    access_key: String,
    secret_key: String,
    region: String,
    from: String,
    http: reqwest::Client,
}

impl Ses {
    pub fn new(access_key: String, secret_key: String, region: String, from: String) -> Self {
        Self {
            access_key,
            secret_key,
            region,
            from,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .expect("http client"),
        }
    }

    fn host(&self) -> String {
        format!("email.{}.amazonaws.com", self.region)
    }

    /// Asks SES about the account, sending nothing: proves the key, the
    /// region and the signing. Returns whether production sending is on.
    pub async fn check(&self) -> Result<String, String> {
        let host = self.host();
        let path = "/v2/email/account";
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let amz_date = sigv4::amz_date(now);
        let auth = sigv4::authorization(&sigv4::Request {
            method: "GET",
            host: &host,
            path,
            query: "",
            content_type: None,
            amz_date: &amz_date,
            payload: b"",
            region: &self.region,
            service: "ses",
            access_key: &self.access_key,
            secret_key: &self.secret_key,
        });
        let r = self
            .http
            .get(format!("https://{host}{path}"))
            .header("x-amz-date", &amz_date)
            .header("authorization", auth)
            .send()
            .await
            .map_err(|e| format!("mail: {e}"))?;
        let status = r.status();
        let body: serde_json::Value = r.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("SES answered {status}"));
        }
        Ok(format!(
            "SES reachable; production sending {}, sending {}",
            body["ProductionAccessEnabled"], body["SendingEnabled"]
        ))
    }
}

#[async_trait]
impl Mailer for Ses {
    fn ready(&self) -> bool {
        true
    }
    async fn send(&self, to: &str, subject: &str, text: &str) -> Result<(), String> {
        let body = json!({
            "FromEmailAddress": self.from,
            "Destination": {"ToAddresses": [to]},
            "Content": {"Simple": {"Subject": {"Data": subject}, "Body": {"Text": {"Data": text}}}},
        })
        .to_string();
        let host = self.host();
        let path = "/v2/email/outbound-emails";
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let amz_date = sigv4::amz_date(now);
        let auth = sigv4::authorization(&sigv4::Request {
            method: "POST",
            host: &host,
            path,
            query: "",
            content_type: Some("application/json"),
            amz_date: &amz_date,
            payload: body.as_bytes(),
            region: &self.region,
            service: "ses",
            access_key: &self.access_key,
            secret_key: &self.secret_key,
        });
        let r = self
            .http
            .post(format!("https://{host}{path}"))
            .header("content-type", "application/json")
            .header("x-amz-date", &amz_date)
            .header("authorization", auth)
            .body(body)
            .send()
            .await
            .map_err(|e| format!("mail: {e}"))?;
        if r.status().is_success() {
            Ok(())
        } else {
            // The status and error type only: the body can echo the recipient.
            let kind = r
                .headers()
                .get("x-amzn-errortype")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .split(':')
                .next()
                .unwrap_or("")
                .to_string();
            Err(format!("mail: SES answered {} {kind}", r.status()))
        }
    }
}

/// AWS Signature Version 4, for the one kind of request the hub makes.
pub mod sigv4 {
    use hmac::{Hmac, Mac};
    use sha2::{Digest, Sha256};

    pub struct Request<'a> {
        pub method: &'a str,
        pub host: &'a str,
        pub path: &'a str,
        /// Already canonical ("a=1&b=2"), or empty.
        pub query: &'a str,
        pub content_type: Option<&'a str>,
        pub amz_date: &'a str,
        pub payload: &'a [u8],
        pub region: &'a str,
        pub service: &'a str,
        pub access_key: &'a str,
        pub secret_key: &'a str,
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn hmac(key: &[u8], data: &str) -> Vec<u8> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any key length");
        mac.update(data.as_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    /// "20150830T123600Z" for a Unix time.
    pub fn amz_date(unix: u64) -> String {
        let days = (unix / 86_400) as i64;
        let secs = unix % 86_400;
        // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!(
            "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
            secs / 3600,
            secs % 3600 / 60,
            secs % 60
        )
    }

    /// The Authorization header value.
    pub fn authorization(r: &Request) -> String {
        let date = &r.amz_date[..8];
        let mut headers: Vec<(&str, &str)> = vec![("host", r.host), ("x-amz-date", r.amz_date)];
        if let Some(ct) = r.content_type {
            headers.push(("content-type", ct));
        }
        headers.sort();
        let canonical_headers: String = headers
            .iter()
            .map(|(k, v)| format!("{k}:{}\n", v.trim()))
            .collect();
        let signed: Vec<&str> = headers.iter().map(|(k, _)| *k).collect();
        let signed = signed.join(";");
        let canonical = format!(
            "{}\n{}\n{}\n{canonical_headers}\n{signed}\n{}",
            r.method,
            r.path,
            r.query,
            hex(&Sha256::digest(r.payload))
        );
        let scope = format!("{date}/{}/{}/aws4_request", r.region, r.service);
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{scope}\n{}",
            r.amz_date,
            hex(&Sha256::digest(canonical.as_bytes()))
        );
        let k_date = hmac(format!("AWS4{}", r.secret_key).as_bytes(), date);
        let k_region = hmac(&k_date, r.region);
        let k_service = hmac(&k_region, r.service);
        let k_signing = hmac(&k_service, "aws4_request");
        let signature = hex(&hmac(&k_signing, &to_sign));
        format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={signature}",
            r.access_key
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // AWS's published SigV4 suite, "get-vanilla".
        #[test]
        fn matches_the_aws_get_vanilla_vector() {
            let auth = authorization(&Request {
                method: "GET",
                host: "example.amazonaws.com",
                path: "/",
                query: "",
                content_type: None,
                amz_date: "20150830T123600Z",
                payload: b"",
                region: "us-east-1",
                service: "service",
                access_key: "AKIDEXAMPLE",
                secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
            });
            assert_eq!(
                auth,
                "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, \
                 SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
            );
        }

        #[test]
        fn formats_the_request_time() {
            assert_eq!(amz_date(1_440_938_160), "20150830T123600Z");
            assert_eq!(amz_date(951_782_400), "20000229T000000Z");
        }
    }
}

/// Keeps what would have been sent, for tests.
#[derive(Default)]
pub struct MemoryMail {
    pub sent: Mutex<Vec<(String, String, String)>>,
}

#[async_trait]
impl Mailer for MemoryMail {
    fn ready(&self) -> bool {
        true
    }
    async fn send(&self, to: &str, subject: &str, text: &str) -> Result<(), String> {
        self.sent
            .lock()
            .unwrap()
            .push((to.into(), subject.into(), text.into()));
        Ok(())
    }
}

#[cfg(test)]
mod smtp_tests {
    use super::*;
    use base64::Engine;
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// What the fake server saw: every command line, and each DATA body.
    #[derive(Default)]
    struct Seen {
        commands: Vec<String>,
        data: Vec<String>,
    }

    /// An SMTP server on loopback that accepts `user`/`pass` with AUTH PLAIN
    /// or LOGIN and refuses any recipient containing "reject", echoing the
    /// address the way real servers do.
    async fn fake_smtp(user: &'static str, pass: &'static str) -> (u16, Arc<Mutex<Seen>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let s = seen.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (r, mut w) = sock.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"220 fake.test ESMTP\r\n").await.unwrap();
                let b64 = base64::engine::general_purpose::STANDARD;
                let good_plain = format!("\0{user}\0{pass}");
                let mut line = String::new();
                loop {
                    line.clear();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    let cmd = line.trim_end().to_string();
                    s.lock().unwrap().commands.push(cmd.clone());
                    let upper = cmd.to_ascii_uppercase();
                    let reply: String = if upper.starts_with("EHLO") {
                        "250-fake.test\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n".into()
                    } else if let Some(rest) = upper.strip_prefix("AUTH PLAIN") {
                        let mut token = cmd[cmd.len() - rest.len()..].trim().to_string();
                        if token.is_empty() {
                            w.write_all(b"334 \r\n").await.unwrap();
                            line.clear();
                            r.read_line(&mut line).await.unwrap();
                            token = line.trim().to_string();
                        }
                        let ok = b64
                            .decode(token)
                            .ok()
                            .map(|d| d == good_plain.as_bytes())
                            .unwrap_or(false);
                        if ok {
                            "235 2.7.0 accepted\r\n".into()
                        } else {
                            format!("535 5.7.8 bad login for {user}\r\n")
                        }
                    } else if upper.starts_with("AUTH LOGIN") {
                        w.write_all(b"334 VXNlcm5hbWU6\r\n").await.unwrap();
                        line.clear();
                        r.read_line(&mut line).await.unwrap();
                        let u = b64.decode(line.trim()).unwrap_or_default();
                        w.write_all(b"334 UGFzc3dvcmQ6\r\n").await.unwrap();
                        line.clear();
                        r.read_line(&mut line).await.unwrap();
                        let p = b64.decode(line.trim()).unwrap_or_default();
                        if u == user.as_bytes() && p == pass.as_bytes() {
                            "235 2.7.0 accepted\r\n".into()
                        } else {
                            "535 5.7.8 bad login\r\n".into()
                        }
                    } else if upper.starts_with("MAIL FROM")
                        || upper.starts_with("NOOP")
                        || upper.starts_with("RSET")
                    {
                        "250 2.0.0 ok\r\n".into()
                    } else if upper.starts_with("RCPT TO") {
                        if upper.contains("REJECT") {
                            format!("550 5.1.1 {} no such user\r\n", &cmd[8..])
                        } else {
                            "250 2.1.5 ok\r\n".into()
                        }
                    } else if upper == "DATA" {
                        w.write_all(b"354 go ahead\r\n").await.unwrap();
                        let mut body = String::new();
                        loop {
                            line.clear();
                            if r.read_line(&mut line).await.unwrap_or(0) == 0 || line == ".\r\n" {
                                break;
                            }
                            body.push_str(&line);
                        }
                        s.lock().unwrap().data.push(body);
                        "250 2.0.0 queued\r\n".into()
                    } else if upper.starts_with("QUIT") {
                        w.write_all(b"221 2.0.0 bye\r\n").await.unwrap();
                        break;
                    } else {
                        "502 5.5.1 unknown command\r\n".into()
                    };
                    w.write_all(reply.as_bytes()).await.unwrap();
                }
            }
        });
        (port, seen)
    }

    fn settings(port: u16, user: &str, pass: &str, return_path: Option<&str>) -> SmtpSettings {
        SmtpSettings {
            host: "127.0.0.1".into(),
            port,
            security: SmtpSecurity::None,
            credentials: Some((user.into(), pass.into())),
            from: "Talyon <no-reply@info.example.com>".into(),
            return_path: return_path.map(Into::into),
            helo: "gd-hub.internal".into(),
            timeout: std::time::Duration::from_secs(5),
        }
    }

    fn verbs(seen: &Seen) -> Vec<String> {
        seen.commands
            .iter()
            .map(|c| {
                c.split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_uppercase()
            })
            .collect()
    }

    #[tokio::test]
    async fn check_logs_in_and_sends_nothing() {
        let (port, seen) = fake_smtp("no-reply@info.example.com", "s3cret").await;
        let smtp = Smtp::new(settings(port, "no-reply@info.example.com", "s3cret", None)).unwrap();
        let said = smtp.check().await.unwrap();
        assert!(said.contains("nothing was sent"), "{said}");
        let seen = seen.lock().unwrap();
        let v = verbs(&seen);
        assert!(v.contains(&"AUTH".to_string()), "logs in: {v:?}");
        assert_eq!(
            seen.commands
                .iter()
                .find(|c| c.starts_with("EHLO"))
                .unwrap(),
            "EHLO gd-hub.internal"
        );
        for never in ["MAIL", "RCPT", "DATA"] {
            assert!(
                !v.contains(&never.to_string()),
                "check must not send ({never}): {v:?}"
            );
        }
        assert!(seen.data.is_empty());
    }

    #[tokio::test]
    async fn a_brands_mail_comes_from_its_own_name_at_our_address() {
        let smtp = Smtp::new(settings(1, "u", "p", None)).unwrap();
        let header = |name: Option<&str>| {
            let m = smtp
                .build_as(name, "member@example.org", "s", "t")
                .unwrap()
                .formatted();
            String::from_utf8(m)
                .unwrap()
                .lines()
                .find(|l| l.starts_with("From:"))
                .unwrap()
                .to_string()
        };
        let tmt = header(Some("TMT Trading"));
        assert!(
            tmt.contains("TMT Trading")
                && tmt.contains("no-reply@info.example.com")
                && !tmt.contains("Talyon"),
            "{tmt}"
        );
        assert!(header(None).contains("Talyon"));
        assert!(
            !header(Some("A\r\nBcc: x@example.org")).contains("Bcc"),
            "a name cannot add a header"
        );
    }

    #[tokio::test]
    async fn check_reports_a_refused_login_without_the_servers_text() {
        let (port, _) = fake_smtp("no-reply@info.example.com", "s3cret").await;
        let smtp = Smtp::new(settings(port, "no-reply@info.example.com", "wrong", None)).unwrap();
        let err = smtp.check().await.unwrap_err();
        assert!(err.contains("535"), "{err}");
        assert!(!err.contains("bad login"), "server text leaked: {err}");
    }

    #[tokio::test]
    async fn send_hands_over_a_complete_message_with_the_return_path() {
        let (port, seen) = fake_smtp("u", "p").await;
        let smtp = Smtp::new(settings(
            port,
            "u",
            "p",
            Some("postmaster@info.example.com"),
        ))
        .unwrap();
        smtp.send("member@example.org", "Your reset code", "Code: 123456\n")
            .await
            .unwrap();
        let seen = seen.lock().unwrap();
        let mail_from = seen
            .commands
            .iter()
            .find(|c| c.to_ascii_uppercase().starts_with("MAIL FROM"))
            .unwrap();
        assert!(
            mail_from.contains("<postmaster@info.example.com>"),
            "bounces go to the postmaster: {mail_from}"
        );
        let rcpts: Vec<_> = seen
            .commands
            .iter()
            .filter(|c| c.to_ascii_uppercase().starts_with("RCPT TO"))
            .collect();
        assert_eq!(rcpts.len(), 1);
        assert!(rcpts[0].contains("<member@example.org>"));
        let data = &seen.data[0];
        assert!(
            data.contains("From: Talyon <no-reply@info.example.com>\r\n"),
            "{data}"
        );
        assert!(data.contains("To: member@example.org\r\n"), "{data}");
        assert!(data.contains("Subject: Your reset code\r\n"), "{data}");
        assert!(data.contains("Date: "), "{data}");
        let mid = data
            .lines()
            .find(|l| l.starts_with("Message-ID: "))
            .expect("a Message-ID");
        assert!(mid.ends_with("@info.example.com>"), "{mid}");
        assert!(
            data.contains("Content-Type: text/plain; charset=utf-8"),
            "{data}"
        );
        assert!(data.contains("Code: 123456"), "{data}");
    }

    #[tokio::test]
    async fn without_a_return_path_the_envelope_sender_is_the_from_address() {
        let (port, seen) = fake_smtp("u", "p").await;
        let smtp = Smtp::new(settings(port, "u", "p", None)).unwrap();
        smtp.send("member@example.org", "s", "t").await.unwrap();
        let seen = seen.lock().unwrap();
        let mail_from = seen
            .commands
            .iter()
            .find(|c| c.to_ascii_uppercase().starts_with("MAIL FROM"))
            .unwrap();
        assert!(
            mail_from.contains("<no-reply@info.example.com>"),
            "{mail_from}"
        );
    }

    #[tokio::test]
    async fn a_refused_recipient_is_an_error_that_does_not_echo_the_address() {
        let (port, _) = fake_smtp("u", "p").await;
        let smtp = Smtp::new(settings(port, "u", "p", None)).unwrap();
        let err = smtp
            .send("reject-me@example.org", "s", "secret body")
            .await
            .unwrap_err();
        assert!(err.contains("550"), "{err}");
        assert!(!err.contains("reject-me"), "recipient leaked: {err}");
        assert!(!err.contains("secret body"));
    }

    #[tokio::test]
    async fn an_unreachable_server_is_an_error() {
        // Bind and drop: nothing listens on the port any more.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let smtp = Smtp::new(settings(port, "u", "p", None)).unwrap();
        assert!(smtp.check().await.is_err());
        assert!(smtp.send("member@example.org", "s", "t").await.is_err());
    }

    #[test]
    fn a_bad_address_is_refused_before_any_connection() {
        let mut s = settings(1, "u", "p", None);
        s.from = "not an address".into();
        assert!(Smtp::new(s).is_err());
        let smtp = Smtp::new(settings(1, "u", "p", None)).unwrap();
        assert!(smtp.build("nope", "s", "t").is_err());
    }

    #[test]
    fn settings_come_from_the_config_and_the_password_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mail-smtp.pass"), "pw-from-file\n").unwrap();
        let toml = format!(
            "secrets_dir = {:?}\n[mail]\nfrom = \"Talyon <no-reply@info.example.com>\"\nprovider = \"smtp\"\nsmtp_user = \"no-reply@info.example.com\"\nsmtp_return_path = \"postmaster@info.example.com\"\n",
            dir.path().display().to_string()
        );
        let cfg: crate::config::Config = toml::from_str(&toml).unwrap();
        let m = cfg.mail.clone().unwrap();
        let s = smtp_settings(&cfg, &m).unwrap();
        assert_eq!(
            (s.host.as_str(), s.port, s.security),
            ("gd-mail", 587, SmtpSecurity::None)
        );
        assert_eq!(
            s.credentials,
            Some(("no-reply@info.example.com".into(), "pw-from-file".into()))
        );
        assert_eq!(
            s.return_path.as_deref(),
            Some("postmaster@info.example.com")
        );

        std::fs::remove_file(dir.path().join("mail-smtp.pass")).unwrap();
        assert!(
            smtp_settings(&cfg, &m)
                .unwrap_err()
                .contains("mail-smtp.pass")
        );

        let mut bad = m.clone();
        bad.smtp_security = "maybe".into();
        bad.smtp_user = String::new();
        assert!(smtp_settings(&cfg, &bad).is_err());
    }

    #[test]
    fn the_server_config_parses_with_the_smtp_lines() {
        let cfg: crate::config::Config = toml::from_str(include_str!(
            "../../../deploy/hub/talyon-hub.test.toml.example"
        ))
        .unwrap();
        let m = cfg.mail.unwrap();
        assert_eq!(m.smtp_host, "mail-relay");
        assert_eq!(m.smtp_user, "no-reply@info.talyon.example");
        assert!(SmtpSecurity::parse(&m.smtp_security).is_ok());
    }
}
