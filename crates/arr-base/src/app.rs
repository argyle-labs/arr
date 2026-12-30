//! One *arr app as the seams see it: its identity plus how to reach every
//! registered instance. Each app crate declares its endpoint table and this
//! value with [`arr_app!`](crate::arr_app), then hands it to [`serve`](crate::serve).

use plugin_toolkit::contract::BoxFuture;

use crate::{ArrClient, Flavor};

pub type Names = fn() -> Result<Vec<String>, String>;
pub type Connect = fn(String) -> BoxFuture<'static, Result<ArrClient, String>>;

#[derive(Clone, Copy)]
pub struct ArrApp {
    pub provider: &'static str,
    pub flavor: Flavor,
    pub default_port: u16,
    pub names: Names,
    pub connect: Connect,
}

impl ArrApp {
    /// Every enabled instance paired with its client, or why it is unreachable.
    pub async fn instances(&self) -> Result<Vec<(String, Result<ArrClient, String>)>, String> {
        let mut out = Vec::new();
        for name in (self.names)()? {
            let client = (self.connect)(name.clone()).await;
            out.push((name, client));
        }
        Ok(out)
    }
}

/// Declares an app's endpoint table (rows come from typed config, never from
/// plugin CRUD operations) and the `APP` value the seams are built from.
#[macro_export]
macro_rules! arr_app {
    ($endpoint:ident, $provider:tt, $flavor:ident, $port:tt) => {
        #[plugin_toolkit::endpoint_resource(
                    plugin = $provider,
                    skip = "list,detail,create,update,delete"
                )]
        pub struct $endpoint {
            pub name: String,
            #[secret]
            pub api_key: String,
        }

        fn names()
        -> ::std::result::Result<::std::vec::Vec<::std::string::String>, ::std::string::String> {
            endpoint_db::list()
                .map(|rows| {
                    rows.into_iter()
                        .filter(|r| r.enabled)
                        .map(|r| r.name)
                        .collect()
                })
                .map_err(|e| format!("{e:#}"))
        }

        fn connect(
            name: ::std::string::String,
        ) -> plugin_toolkit::contract::BoxFuture<
            'static,
            ::std::result::Result<$crate::ArrClient, ::std::string::String>,
        > {
            ::std::boxed::Box::pin(async move {
                let row = endpoint_db::get(&name)
                    .map_err(|e| format!("{e:#}"))?
                    .ok_or_else(|| format!("{} endpoint '{name}' not registered", $provider))?;
                if !row.enabled {
                    return Err(format!("{} endpoint '{name}' is disabled", $provider));
                }
                let base_url = plugin_toolkit::route::resolve_reachable(&name, &row.routes, false)
                    .await
                    .map_err(|e| format!("{e:#}"))?;
                Ok($crate::ArrClient::new($crate::ArrConfig::new(
                    base_url,
                    row.api_key,
                    $crate::Flavor::$flavor,
                )))
            })
        }

        pub const APP: $crate::app::ArrApp = $crate::app::ArrApp {
            provider: $provider,
            flavor: $crate::Flavor::$flavor,
            default_port: $port,
            names,
            connect,
        };
    };
}
