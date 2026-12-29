//! The cluster's own certificate authority, and each node's certificate from it.
//!
//! Every connection between nodes is TLS both ways, each side showing a certificate the cluster's CA
//! signed: a node that never joined has none, and a token alone gives none (see `join`).

use anyhow::{Context, Result, anyhow};
use rcgen::{BasicConstraints, CertificateParams, CertificateSigningRequestParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, SanType};
use sha2::{Digest, Sha256};

/// A CA made for one cluster: its certificate and its key, in PEM.
pub fn new_ca(cluster: &str) -> Result<(String, String)> {
    let key = KeyPair::generate()?;
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.distinguished_name.push(DnType::CommonName, format!("Sluurp cluster {cluster}"));
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    params.not_after = rcgen::date_time_ymd(2126, 1, 1);
    let cert = params.self_signed(&key)?;
    Ok((cert.pem(), key.serialize_pem()))
}

/// A key for this node, and the request for its certificate.
pub fn new_key() -> Result<(KeyPair, String)> {
    let key = KeyPair::generate()?;
    let csr = CertificateParams::new(Vec::<String>::new())?.serialize_request(&key)?.pem()?;
    Ok((key, csr))
}

fn host_of(addr: &str) -> &str {
    match addr.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h.trim_start_matches('[').trim_end_matches(']'),
        _ => addr,
    }
}

/// The certificate the CA signs for the node at `addr`: its name and address the CA chooses, not the
/// request; good for serving and for connecting.
pub fn sign(ca_cert: &str, ca_key: &str, csr: &str, node: &str, addr: &str) -> Result<String> {
    let key = KeyPair::from_pem(ca_key)?;
    let issuer = Issuer::from_ca_cert_pem(ca_cert, key)?;
    let mut request = CertificateSigningRequestParams::from_pem(csr).context("the certificate request")?;
    let host = host_of(addr).to_string();
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.distinguished_name.push(DnType::CommonName, node);
    params.subject_alt_names = vec![san(&host)?, san("localhost")?, san("127.0.0.1")?];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth, ExtendedKeyUsagePurpose::ClientAuth];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
    params.not_after = rcgen::date_time_ymd(2126, 1, 1);
    request.params = params;
    Ok(request.signed_by(&issuer)?.pem())
}

fn san(host: &str) -> Result<SanType> {
    Ok(match host.parse::<std::net::IpAddr>() {
        Ok(ip) => SanType::IpAddress(ip),
        Err(_) => SanType::DnsName(host.to_string().try_into().map_err(|e| anyhow!("{host}: {e:?}"))?),
    })
}

/// The SHA-256 of a PEM certificate's DER, in hex: what a join token pins the CA by.
pub fn fingerprint(pem: &str) -> Result<String> {
    let der = rustls_pemfile_der(pem)?;
    Ok(Sha256::digest(&der).iter().map(|b| format!("{b:02x}")).collect())
}

fn rustls_pemfile_der(pem: &str) -> Result<Vec<u8>> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    Ok(CertificateDer::from_pem_slice(pem.as_bytes()).map_err(|e| anyhow!("not a certificate: {e:?}"))?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_certificate_comes_from_the_cluster_ca() {
        let (ca, ca_key) = new_ca("test").unwrap();
        let (_key, csr) = new_key().unwrap();
        let cert = sign(&ca, &ca_key, &csr, "n1", "10.0.0.5:7946").unwrap();
        assert!(cert.starts_with("-----BEGIN CERTIFICATE-----"));
        assert_eq!(fingerprint(&ca).unwrap().len(), 64);
    }
}
