//! Limites de débit, par adresse IP puis par compte. En mémoire : une seule instance de l'API.

use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    num::NonZeroU32,
    sync::Arc,
    time::Duration,
};

use anyhow::Context;
use axum::{Router, extract::ConnectInfo, http::Request, response::IntoResponse};
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};
use tower_governor::{
    GovernorError, GovernorLayer, governor::GovernorConfigBuilder, key_extractor::KeyExtractor,
};
use uuid::Uuid;

use crate::{AppState, error::ApiError};

/// Tentatives par adresse e-mail, quelle que soit l'origine : 10 d'affilée, puis une par minute.
const LOGIN_BURST: NonZeroU32 = NonZeroU32::new(10).unwrap();
const CLEANUP: Duration = Duration::from_secs(300);

pub struct AccountLimits {
    users: Arc<DefaultKeyedRateLimiter<Uuid>>,
    logins: Arc<DefaultKeyedRateLimiter<[u8; 32]>>,
}

impl AccountLimits {
    pub fn new(per_minute: u32) -> anyhow::Result<Self> {
        let rate = NonZeroU32::new(per_minute).context("limite de débit nulle")?;
        let limits = Self {
            users: Arc::new(RateLimiter::keyed(Quota::per_minute(rate))),
            logins: Arc::new(RateLimiter::keyed(
                Quota::per_minute(NonZeroU32::MIN).allow_burst(LOGIN_BURST),
            )),
        };
        let (users, logins) = (limits.users.clone(), limits.logins.clone());
        forget_idle(move || {
            users.retain_recent();
            logins.retain_recent();
        });
        Ok(limits)
    }

    pub fn check_user(&self, user: Uuid) -> Result<(), ApiError> {
        self.users
            .check_key(&user)
            .map_err(|_| ApiError::TooManyRequests)
    }

    pub fn check_login(&self, email_hash: [u8; 32]) -> Result<(), ApiError> {
        self.logins
            .check_key(&email_hash)
            .map_err(|_| ApiError::TooManyRequests)
    }
}

/// Sans ce nettoyage, chaque nouvelle adresse occuperait la mémoire pour toujours.
fn forget_idle(clean: impl Fn() + Send + 'static) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(CLEANUP);
        loop {
            tick.tick().await;
            clean();
        }
    });
}

pub fn by_ip(
    router: Router<AppState>,
    per_minute: u32,
    trust_proxy: bool,
) -> anyhow::Result<Router<AppState>> {
    anyhow::ensure!(per_minute > 0, "limite de débit nulle");
    let config = GovernorConfigBuilder::default()
        .period(Duration::from_secs(60) / per_minute)
        .burst_size(per_minute)
        .key_extractor(ClientIp { trust_proxy })
        .finish()
        .context("limite de débit invalide")?;
    let limiter = config.limiter().clone();
    forget_idle(move || limiter.retain_recent());
    Ok(router.layer(
        GovernorLayer::new(config).error_handler(|error| match error {
            GovernorError::TooManyRequests { wait_time, .. } => {
                let mut response = ApiError::TooManyRequests.into_response();
                response
                    .headers_mut()
                    .insert("retry-after", wait_time.max(1).into());
                response
            }
            _ => ApiError::Internal(anyhow::anyhow!("adresse du client inconnue")).into_response(),
        }),
    ))
}

#[derive(Clone, Copy)]
struct ClientIp {
    trust_proxy: bool,
}

impl KeyExtractor for ClientIp {
    type Key = IpAddr;

    fn extract<T>(&self, request: &Request<T>) -> Result<IpAddr, GovernorError> {
        let forwarded = if self.trust_proxy {
            // Seule la dernière adresse vient de notre proxy, le client peut inventer les autres.
            request
                .headers()
                .get_all("x-forwarded-for")
                .iter()
                .next_back()
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next())
                .and_then(|ip| ip.trim().parse().ok())
        } else {
            None
        };
        forwarded
            .or_else(|| {
                request
                    .extensions()
                    .get::<ConnectInfo<SocketAddr>>()
                    .map(|info| info.0.ip())
            })
            .map(network)
            .ok_or(GovernorError::UnableToExtractKey)
    }
}

/// En IPv6, un même abonné dispose de tout un bloc /64.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(forwarded: &str) -> Request<()> {
        let mut request = Request::builder()
            .header("x-forwarded-for", forwarded)
            .body(())
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 1], 1))));
        request
    }

    #[test]
    fn a_client_cannot_choose_its_address() {
        let ip = |trust_proxy, raw| {
            ClientIp { trust_proxy }
                .extract(&request(raw))
                .unwrap()
                .to_string()
        };
        assert_eq!(ip(false, "1.2.3.4"), "10.0.0.1");
        assert_eq!(ip(true, "6.6.6.6, 1.2.3.4"), "1.2.3.4");
        assert_eq!(ip(true, "illisible"), "10.0.0.1");
    }

    #[test]
    fn an_ipv6_subscriber_counts_once() {
        let one: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let two: IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
        assert_eq!(network(one), network(two));
    }
}
