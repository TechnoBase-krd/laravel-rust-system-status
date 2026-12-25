use std::sync::Arc;
use std::time::{Duration, Instant};

use hickory_resolver::TokioResolver;
use hickory_resolver::proto::rr::RecordType;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use super::http::host_of;
use super::{Checking, Probe, ProbeResult};
use crate::config::settings;
use crate::support::time;

/// Opens and closes a connection, for a service without an HTTP address.
pub struct TcpPortProbe {
    host: String,
    port: u16,
}

impl TcpPortProbe {
    pub fn new(host: &str, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }
}

impl Probe for TcpPortProbe {
    fn name(&self) -> String {
        format!("TCP {}:{}", self.host, self.port)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let (host, port, started) = (&self.host, self.port, Instant::now());
            if connect(host, port).await.is_none() {
                return Ok(ProbeResult::outage(format!("Could not connect to {host}:{port}")));
            }

            let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);

            Ok(if ms >= settings().thresholds.slow_probe_ms {
                ProbeResult::degraded(format!("Connecting to {host}:{port} took {ms} ms"))
            } else {
                ProbeResult::ok("")
            })
        })
    }
}

/// Whether a name has a record in the DNS.
pub struct DnsProbe {
    host: String,
    kind: String,
}

impl DnsProbe {
    pub fn new(host: &str) -> Self {
        Self::record(host, "A")
    }

    /// Any of `A`, `AAAA`, `CNAME`, `MX`, `TXT` and `NS`.
    pub fn record(host: &str, kind: &str) -> Self {
        Self {
            host: host.into(),
            kind: kind.to_uppercase(),
        }
    }
}

impl Probe for DnsProbe {
    fn name(&self) -> String {
        format!("DNS {} {}", self.kind, self.host)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let kind = match self.kind.as_str() {
                "A" => RecordType::A,
                "AAAA" => RecordType::AAAA,
                "CNAME" => RecordType::CNAME,
                "MX" => RecordType::MX,
                "TXT" => RecordType::TXT,
                "NS" => RecordType::NS,
                other => return Ok(ProbeResult::skipped(format!("Unsupported record type {other}"))),
            };
            let Ok(resolver) = TokioResolver::builder_tokio() else {
                return Ok(ProbeResult::skipped("The DNS settings of this server cannot be read"));
            };
            let found = timeout(patience(), resolver.build().lookup(self.host.as_str(), kind)).await;
            let count = match found {
                Ok(Ok(records)) => records.iter().count(),
                _ => 0,
            };

            Ok(if count == 0 {
                ProbeResult::outage(format!("No {} record for {}", self.kind, self.host))
            } else {
                ProbeResult::ok(format!("{count} {} record(s)", self.kind))
            })
        })
    }
}

/// How many days are left before a TLS certificate expires.
///
/// Only the date is checked, so an expired certificate can still be read.
#[derive(Default)]
pub struct SslCertificateProbe {
    host: Option<String>,
    port: Option<u16>,
    warn_days: Option<i64>,
}

impl SslCertificateProbe {
    /// The certificate of `APP_URL`.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn host(host: &str) -> Self {
        Self {
            host: Some(host.into()),
            ..Self::default()
        }
    }

    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);

        self
    }

    /// Degraded when fewer days are left. The default is 14.
    pub fn warn_days(mut self, days: i64) -> Self {
        self.warn_days = Some(days);

        self
    }
}

impl Probe for SslCertificateProbe {
    fn name(&self) -> String {
        let port = self.port.map(|port| format!(":{port}")).unwrap_or_default();

        format!("TLS certificate {}{port}", self.host.as_deref().unwrap_or("APP_URL"))
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let url = laravel::config().app.url.clone();
            if self.host.is_none() && !url.starts_with("https://") {
                return Ok(ProbeResult::skipped("APP_URL does not use HTTPS"));
            }
            let Some(host) = self.host.clone().or_else(|| host_of(&url)) else {
                return Ok(ProbeResult::skipped("No host (set one, or APP_URL)"));
            };
            let port = self.port.unwrap_or(443);

            let Some(certificate) = certificate_of(&host, port).await else {
                return Ok(ProbeResult::outage(format!(
                    "Could not open a TLS connection to {host}:{port}"
                )));
            };
            let Ok((_, certificate)) = x509_parser::parse_x509_certificate(&certificate) else {
                return Ok(ProbeResult::outage(format!("Could not read the certificate of {host}")));
            };

            let (now, ends) = (time::now().as_second(), certificate.validity().not_after.timestamp());
            let days = (ends - now).div_euclid(86_400);
            let date = time::local(time::from_unix(ends)).date();

            Ok(match days {
                _ if ends <= now => ProbeResult::outage(format!("The certificate of {host} expired on {date}")),
                _ if days < self.warn_days.unwrap_or(14) => {
                    ProbeResult::degraded(format!("The certificate of {host} expires in {days} days ({date})"))
                }
                _ => ProbeResult::ok(format!("Valid until {date} ({days} days)")),
            })
        })
    }
}

fn patience() -> Duration {
    Duration::from_secs(settings().thresholds.probe_timeout_seconds.into())
}

async fn connect(host: &str, port: u16) -> Option<TcpStream> {
    timeout(patience(), TcpStream::connect((host, port))).await.ok()?.ok()
}

async fn certificate_of(host: &str, port: u16) -> Option<Vec<u8>> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).ok()?;
    let stream = connect(host, port).await?;
    let connector = TlsConnector::from(Arc::new(config));
    let stream = timeout(patience(), connector.connect(name, stream)).await.ok()?.ok()?;
    let certificate = stream.get_ref().1.peer_certificates()?.first()?;

    Some(certificate.to_vec())
}

/// Accepts every certificate, to read the date of one that is no longer valid. Nothing is sent
/// over such a connection.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
