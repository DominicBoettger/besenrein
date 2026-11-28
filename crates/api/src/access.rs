use axum::{
    Router,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ipnet::IpNet;
use std::net::{IpAddr, SocketAddr};

#[derive(Clone, Default)]
pub struct AccessPolicy {
    pub block_external: bool,
    pub local_networks: Vec<IpNet>,
    pub basic_auth: Option<(String, String)>,
}

pub fn protect(router: Router, policy: AccessPolicy) -> Router {
    router.layer(middleware::from_fn_with_state(policy, enforce))
}

async fn enforce(State(policy): State<AccessPolicy>, request: Request, next: Next) -> Response {
    if policy.block_external {
        let allowed = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .is_some_and(|peer| {
                let ip = peer.0.ip().to_canonical();
                ip.is_loopback()
                    || match ip {
                        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
                        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
                    }
                    || policy
                        .local_networks
                        .iter()
                        .any(|network| network.contains(&ip))
            });
        if !allowed {
            return (
                StatusCode::IM_A_TEAPOT,
                "External access to Valetudo is blocked.",
            )
                .into_response();
        }
    }
    if let Some((user, password)) = policy.basic_auth {
        let expected = STANDARD.encode(format!("{user}:{password}"));
        let presented = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("basic"))
            .map(|(_, v)| v.as_bytes());
        if presented != Some(expected.as_bytes()) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Basic realm=\"Valetudo\"")],
            )
                .into_response();
        }
    }
    next.run(request).await
}
