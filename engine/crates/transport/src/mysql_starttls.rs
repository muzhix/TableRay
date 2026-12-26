use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use tableray_domain::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

const MYSQL_CAP_LONG_PASSWORD: u32 = 0x0000_0001;
const MYSQL_CAP_PROTOCOL_41: u32 = 0x0000_0200;
const MYSQL_CAP_SSL: u32 = 0x0000_0800;
const MYSQL_CAP_SECURE_CONNECTION: u32 = 0x0000_8000;

/// Performs a genuine MySQL StartTLS cryptographic handshake using TableRay's shared
/// `rustls::ClientConfig` (`VerifyCaOnlyVerifier`), rejecting any untrusted/invalid CA
/// chain immediately and returning a verified SAN name from the peer leaf certificate.
///
/// This works around `mysql_async 0.36.2`'s `DangerousVerifier` bug where
/// `skip_domain_validation` checks `e.to_string().contains("NotValidForName")` which
/// never matches `rustls 0.23`'s `Display` output.
pub async fn verify_mysql_starttls_and_extract_san(
    host: &str,
    port: u16,
    client_config: Arc<ClientConfig>,
) -> Result<Option<String>, EngineError> {
    let connect_fut = async {
        let mut stream = TcpStream::connect((host, port)).await.map_err(|err| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                true,
                format!("Failed to connect TCP to MySQL {host}:{port}: {err}"),
                "Verify host and port reachability.",
            )
        })?;

        // 1. Read MySQL Initial Handshake packet header (3-byte LE length + 1-byte seq).
        let mut header = [0u8; 4];
        stream.read_exact(&mut header).await.map_err(|err| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed reading MySQL handshake header: {err}"),
                "Verify the target port serves MySQL protocol.",
            )
        })?;
        let payload_len =
            usize::from(header[0]) | (usize::from(header[1]) << 8) | (usize::from(header[2]) << 16);
        let mut payload = vec![0u8; payload_len];
        stream.read_exact(&mut payload).await.map_err(|err| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed reading MySQL handshake payload: {err}"),
                "Verify the target port serves MySQL protocol.",
            )
        })?;

        // Verify server advertises CLIENT_SSL capability flag in handshake v10.
        if payload.is_empty() || payload[0] != 10 {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "Unexpected MySQL handshake protocol version (expected v10).",
                "Verify target is MySQL 8.4.",
            ));
        }
        let nul_pos = payload[1..].iter().position(|&b| b == 0).ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "Malformed MySQL handshake server version string.",
                "Check target server health.",
            )
        })? + 1;
        // After NUL: 4 bytes conn_id + 8 bytes auth_plugin_data_part_1 + 1 byte filler = 13 bytes,
        // followed by 2 bytes lower capability flags.
        let cap_offset = nul_pos + 1 + 4 + 8 + 1;
        if payload.len() < cap_offset + 2 {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "Truncated MySQL handshake packet.",
                "Check target server health.",
            ));
        }
        let lower_caps = u32::from(u16::from_le_bytes([
            payload[cap_offset],
            payload[cap_offset + 1],
        ]));
        if (lower_caps & MYSQL_CAP_SSL) == 0 {
            return Err(EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "MySQL server does not advertise TLS (CLIENT_SSL) support; refusing silent downgrade.",
                "Enable TLS on the MySQL server or switch TLS policy explicitly.",
            ));
        }

        // 2. Send 36-byte MySQL SSLRequest packet (payload=32 bytes, seq=1).
        let caps = MYSQL_CAP_LONG_PASSWORD
            | MYSQL_CAP_PROTOCOL_41
            | MYSQL_CAP_SSL
            | MYSQL_CAP_SECURE_CONNECTION;
        let mut ssl_req = [0u8; 36];
        ssl_req[0] = 32; // payload length LE
        ssl_req[3] = 1; // sequence id = 1
        ssl_req[4..8].copy_from_slice(&caps.to_le_bytes());
        ssl_req[8..12].copy_from_slice(&(16 * 1024 * 1024_u32).to_le_bytes());
        ssl_req[12] = 45; // utf8mb4_general_ci
        stream.write_all(&ssl_req).await.map_err(|err| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed sending MySQL SSLRequest: {err}"),
                "Verify network connectivity.",
            )
        })?;

        // 3. Perform real rustls TLS handshake with shared ClientConfig (VerifyCaOnlyVerifier).
        let server_name = ServerName::try_from(host.to_owned()).map_err(|err| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Invalid server name '{host}': {err}"),
                "Check the connection host field.",
            )
        })?;
        let connector = TlsConnector::from(client_config);
        let tls_stream = connector
            .connect(server_name, stream)
            .await
            .map_err(|err| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!("MySQL TLS VerifyCA handshake rejected server certificate: {err}"),
                    "Verify the server certificate chain against the configured CA.",
                )
            })?;

        let verified_san = tls_stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|certs| certs.first())
            .and_then(|leaf| extract_first_san_from_der(leaf.as_ref()));

        Ok(verified_san)
    };

    tokio::time::timeout(Duration::from_secs(10), connect_fut)
        .await
        .map_err(|_| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                true,
                "Timed out during MySQL StartTLS CA verification.",
                "Verify host reachability and firewall rules.",
            )
        })?
}

/// Extracts the first DNS or IP Subject Alternative Name from a DER-encoded X.509 certificate.
///
/// Minimal zero-dependency ASN.1 DER scanner locating OID `2.5.29.17` (`subjectAltName`).
pub fn extract_first_san_from_der(der: &[u8]) -> Option<String> {
    // OID 2.5.29.17 encoded as DER TLV: 0x06 0x03 0x55 0x1D 0x11
    const SAN_OID_TLV: &[u8] = &[0x06, 0x03, 0x55, 0x1D, 0x11];

    let oid_pos = der
        .windows(SAN_OID_TLV.len())
        .position(|w| w == SAN_OID_TLV)?;
    let mut rest = &der[oid_pos + SAN_OID_TLV.len()..];

    // Optional critical BOOLEAN (tag 0x01)
    if let Some((tag, _, after)) = read_tlv(rest) {
        if tag == 0x01 {
            rest = after;
        }
    }

    // Extension extnValue is an OCTET STRING (tag 0x04) wrapping a GeneralNames SEQUENCE (tag 0x30)
    let (octet_tag, octet_val, _) = read_tlv(rest)?;
    if octet_tag != 0x04 {
        return None;
    }
    let (seq_tag, mut seq_val, _) = read_tlv(octet_val)?;
    if seq_tag != 0x30 {
        return None;
    }

    while !seq_val.is_empty() {
        let (gn_tag, gn_val, next) = read_tlv(seq_val)?;
        match gn_tag {
            // [2] dNSName (IA5String)
            0x82 => {
                if let Ok(dns) = std::str::from_utf8(gn_val) {
                    if !dns.is_empty() {
                        return Some(dns.to_owned());
                    }
                }
            }
            // [7] iPAddress (4 bytes IPv4 or 16 bytes IPv6)
            0x87 => {
                if gn_val.len() == 4 {
                    let ip = Ipv4Addr::new(gn_val[0], gn_val[1], gn_val[2], gn_val[3]);
                    return Some(ip.to_string());
                }
                if gn_val.len() == 16 {
                    let arr: [u8; 16] = gn_val.try_into().ok()?;
                    return Some(Ipv6Addr::from(arr).to_string());
                }
            }
            _ => {}
        }
        seq_val = next;
    }

    None
}

fn read_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let &tag = input.first()?;
    let &len_byte = input.get(1)?;
    let (len, header_len) = if (len_byte & 0x80) == 0 {
        (usize::from(len_byte), 2)
    } else {
        let num_octets = usize::from(len_byte & 0x7F);
        if num_octets == 0 || num_octets > 4 || input.len() < 2 + num_octets {
            return None;
        }
        let mut len = 0usize;
        for &b in &input[2..2 + num_octets] {
            len = (len << 8) | usize::from(b);
        }
        (len, 2 + num_octets)
    };
    let end = header_len.checked_add(len)?;
    if input.len() < end {
        return None;
    }
    Some((tag, &input[header_len..end], &input[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_dns_san_from_synthetic_der_fragment() {
        // OID 2.5.29.17 + OCTET STRING(SEQUENCE(dNSName "localhost"))
        let dns = b"localhost";
        let mut seq = vec![0x82, dns.len() as u8];
        seq.extend_from_slice(dns);
        let mut ext_val = vec![0x30, seq.len() as u8];
        ext_val.extend_from_slice(&seq);
        let mut der = vec![0x06, 0x03, 0x55, 0x1D, 0x11, 0x04, ext_val.len() as u8];
        der.extend_from_slice(&ext_val);

        assert_eq!(
            extract_first_san_from_der(&der).as_deref(),
            Some("localhost")
        );
    }

    #[test]
    fn extracts_ipv4_san_from_synthetic_der_fragment() {
        let seq = [0x87, 0x04, 127, 0, 0, 1];
        let mut ext_val = vec![0x30, seq.len() as u8];
        ext_val.extend_from_slice(&seq);
        let mut der = vec![0x06, 0x03, 0x55, 0x1D, 0x11, 0x04, ext_val.len() as u8];
        der.extend_from_slice(&ext_val);

        assert_eq!(
            extract_first_san_from_der(&der).as_deref(),
            Some("127.0.0.1")
        );
    }
}
