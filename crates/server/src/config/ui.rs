use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
pub struct UiBootstrap {
    pub api_base: String,
    pub login_redirect_path: String,
    pub allow_loopback_http: bool,
}
fn path(value: &str) -> bool {
    value.starts_with('/')
        && !value.starts_with("//")
        && value.len() <= 2048
        && !value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '?' | '#' | '\\'))
        && !value.split('/').any(|p| matches!(p, "." | ".."))
        && !value.to_ascii_lowercase().contains("%2e")
}
impl UiBootstrap {
    pub fn new(
        api_base: String,
        login_redirect_path: String,
        allow_loopback_http: bool,
    ) -> Result<Self, &'static str> {
        if !path(&login_redirect_path) {
            return Err("invalid_login_redirect_path");
        }
        if api_base.starts_with('/') {
            if !path(&api_base) {
                return Err("invalid_api_base");
            }
        } else {
            let url = url::Url::parse(&api_base).map_err(|_| "invalid_api_base")?;
            let local = url.host_str().is_some_and(|host| {
                host == "localhost"
                    || host
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            });
            if api_base.len() > 2048
                || !(url.scheme() == "https"
                    || (allow_loopback_http && url.scheme() == "http" && local))
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err("invalid_api_base");
            }
        }
        Ok(Self {
            api_base,
            login_redirect_path,
            allow_loopback_http,
        })
    }
}
impl Default for UiBootstrap {
    fn default() -> Self {
        Self {
            api_base: "/api/v1/".into(),
            login_redirect_path: "/login/callback".into(),
            allow_loopback_http: false,
        }
    }
}
