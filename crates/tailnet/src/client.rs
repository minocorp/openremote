use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures::TryStreamExt;
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Empty};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;

use crate::bus::{self, WATCH_MASK};
use crate::status::RawStatus;
use crate::{BusEvents, LocalApiConnector, Status, TailnetError, WhoIs};

const HOST: &str = "local-tailscaled.sock";
const STATUS: &str = "/localapi/v0/status";
const WHOIS: &str = "/localapi/v0/whois";
const WATCH_IPN_BUS: &str = "/localapi/v0/watch-ipn-bus";

#[derive(Clone)]
pub struct LocalApi {
    connector: Arc<dyn LocalApiConnector>,
}

impl fmt::Debug for LocalApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalApi").finish_non_exhaustive()
    }
}

impl LocalApi {
    pub fn new(connector: Arc<dyn LocalApiConnector>) -> Self {
        Self { connector }
    }

    pub async fn status(&self) -> Result<Status, TailnetError> {
        self.get_json::<RawStatus>(STATUS).await?.into_running()
    }

    pub async fn whois(&self, address: SocketAddr) -> Result<WhoIs, TailnetError> {
        let path = format!("{WHOIS}?addr={}&proto=udp", query_escape(&address.to_string()));
        self.get_json(&path).await.map_err(peer_not_found)
    }

    pub async fn watch(&self) -> Result<BusEvents, TailnetError> {
        let body = self.get(&format!("{WATCH_IPN_BUS}?mask={WATCH_MASK}")).await?;
        Ok(bus::events(
            body.into_data_stream().map_err(TailnetError::connection),
        ))
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, TailnetError> {
        let body = self
            .get(path)
            .await?
            .collect()
            .await
            .map_err(TailnetError::connection)?
            .to_bytes();
        serde_json::from_slice(&body).map_err(TailnetError::malformed)
    }

    async fn get(&self, path: &str) -> Result<Incoming, TailnetError> {
        let connection = self
            .connector
            .connect()
            .await
            .map_err(TailnetError::Unreachable)?;
        let request = request(path, connection.token.as_deref())?;
        let (mut sender, driver) = http1::handshake(TokioIo::new(connection.stream))
            .await
            .map_err(TailnetError::connection)?;
        tokio::spawn(driver);
        let response = sender
            .send_request(request)
            .await
            .map_err(TailnetError::connection)?;
        accepted(response).await
    }
}

fn request(path: &str, token: Option<&str>) -> Result<Request<Empty<Bytes>>, TailnetError> {
    let request = Request::get(path).header(header::HOST, HOST);
    let request = match token {
        Some(token) => request.header(header::AUTHORIZATION, basic_auth(token)),
        None => request,
    };
    Ok(request.body(Empty::new())?)
}

fn basic_auth(token: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!(":{token}")))
}

async fn accepted(response: Response<Incoming>) -> Result<Incoming, TailnetError> {
    let status = response.status();
    if status == StatusCode::OK {
        return Ok(response.into_body());
    }
    let message = response
        .into_body()
        .collect()
        .await
        .map_or_default(|body| String::from_utf8_lossy(&body.to_bytes()).trim().to_owned());
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => TailnetError::AccessDenied(message),
        _ => TailnetError::Rejected {
            status: status.as_u16(),
            message,
        },
    })
}

fn peer_not_found(error: TailnetError) -> TailnetError {
    match error {
        TailnetError::Rejected { status: 404, .. } => TailnetError::PeerNotFound,
        other => other,
    }
}

fn query_escape(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_values_escape_everything_but_unreserved_characters() {
        assert_eq!(query_escape("100.64.0.1:41900"), "100.64.0.1%3A41900");
        assert_eq!(
            query_escape("[fd7a:115c:a1e0::1]:41900"),
            "%5Bfd7a%3A115c%3Aa1e0%3A%3A1%5D%3A41900"
        );
    }

    #[test]
    fn the_token_is_the_basic_auth_password_of_an_empty_user() {
        assert_eq!(basic_auth("secret-token"), "Basic OnNlY3JldC10b2tlbg==");
    }
}
