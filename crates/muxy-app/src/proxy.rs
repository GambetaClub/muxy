use std::sync::{PoisonError, RwLock};

use muxy_app_core::settings::ProxySettings;

#[cfg(not(test))]
static APP: RwLock<Option<ProxySettings>> = RwLock::new(None);

#[cfg(test)]
thread_local! {
    static APP: RwLock<Option<ProxySettings>> = const { RwLock::new(None) };
}

fn with_app<T>(use_proxy: impl FnOnce(&RwLock<Option<ProxySettings>>) -> T) -> T {
    #[cfg(not(test))]
    return use_proxy(&APP);
    #[cfg(test)]
    APP.with(use_proxy)
}

pub(crate) fn use_for_app(proxy: Option<&ProxySettings>) {
    with_app(|app| {
        *app.write().unwrap_or_else(PoisonError::into_inner) =
            proxy.filter(|proxy| proxy.global).cloned();
    });
}

fn app() -> Option<ProxySettings> {
    with_app(|app| app.read().unwrap_or_else(PoisonError::into_inner).clone())
}

pub(crate) fn configure(
    builder: reqwest::blocking::ClientBuilder,
) -> reqwest::Result<reqwest::blocking::ClientBuilder> {
    let Some(proxy) = app() else {
        return Ok(builder);
    };
    let mut route = reqwest::Proxy::all(proxy.url_with_remote_names())?.no_proxy(
        reqwest::NoProxy::from_string(&proxy.bypass_hosts().join(",")),
    );
    if !proxy.username.is_empty() && proxy.password.is_empty() {
        route = route.basic_auth(&proxy.username, "");
    }
    Ok(builder.proxy(route))
}
