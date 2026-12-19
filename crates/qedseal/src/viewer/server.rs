//! A local, single-user HTTP server for one receipt. Binds to 127.0.0.1 only.

use super::page;
use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::receipt::verify::{VerifyOptions, verify_receipt};
use crate::receipt::{read_receipt, statement_unverified};
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Response, Server};

pub struct Viewer {
    pub server: Server,
    pub url: String,
    cwd: PathBuf,
    receipt: PathBuf,
}

/// The page for a receipt, with a quick signature and digest check (no re-run).
pub fn page_for(cwd: &Path, receipt: &Path, live: bool) -> QedResult<String> {
    let file = read_receipt(&if receipt.is_absolute() {
        receipt.to_path_buf()
    } else {
        cwd.join(receipt)
    })?;
    let st = statement_unverified(&file)?;
    let status = match verify_receipt(
        cwd,
        receipt,
        &VerifyOptions {
            rerun: false,
            ..Default::default()
        },
    ) {
        Ok(r) => format!(
            "valid; {} subject digest(s) match ({}).",
            r.subjects_checked, r.trusted_by
        ),
        Err(e) => format!(
            "NOT VALID: {} ({}). Do not rely on this receipt.",
            e.message,
            e.kind.as_str()
        ),
    };
    Ok(page::render(
        &receipt.display().to_string(),
        &st,
        &file.signer.keyid,
        &status,
        live,
    ))
}

impl Viewer {
    /// Bind to 127.0.0.1:`port` (0 picks a free port).
    pub fn bind(cwd: &Path, receipt: &Path, port: u16) -> QedResult<Viewer> {
        let server = Server::http(("127.0.0.1", port)).map_err(|e| {
            QedError::new(
                ErrorKind::Io,
                format!("cannot listen on 127.0.0.1:{port}: {e}"),
            )
        })?;
        let addr = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| QedError::new(ErrorKind::Internal, "no IP address"))?;
        Ok(Viewer {
            server,
            url: format!("http://{addr}/"),
            cwd: cwd.to_path_buf(),
            receipt: receipt.to_path_buf(),
        })
    }

    /// Serve until the process is stopped (or `max` requests when given, for tests).
    pub fn serve(&self, max: Option<usize>) {
        let html = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..])
            .expect("static header");
        let json = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
            .expect("static header");
        for (served, req) in self.server.incoming_requests().enumerate() {
            let resp = match (req.method(), req.url()) {
                (Method::Get, "/") => match page_for(&self.cwd, &self.receipt, true) {
                    Ok(p) => Response::from_string(p).with_header(html.clone()),
                    Err(e) => {
                        Response::from_string(format!("<p>{}</p>", page::esc(&e.to_string())))
                            .with_header(html.clone())
                            .with_status_code(500)
                    }
                },
                (Method::Post, "/recheck") => {
                    let body = match verify_receipt(
                        &self.cwd,
                        &self.receipt,
                        &VerifyOptions {
                            rerun: true,
                            ..Default::default()
                        },
                    ) {
                        Ok(r) => serde_json::to_string(&r).unwrap_or_default(),
                        Err(e) => serde_json::json!({ "error": e }).to_string(),
                    };
                    Response::from_string(body).with_header(json.clone())
                }
                _ => Response::from_string("not found").with_status_code(404),
            };
            let _ = req.respond(resp);
            if max.is_some_and(|m| served + 1 >= m) {
                break;
            }
        }
    }
}
