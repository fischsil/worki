use serde_json::Value;

use super::platform;

/// worki's address by this computer's Tailscale name: the HTTPS address of a `tailscale serve`
/// that proxies to worki, else, when other computers may connect, the name with worki's port.
pub fn origin(port: u16, remote: bool) -> Option<String> {
    if let Some(origin) = cli(&["serve", "status", "--json"]).and_then(|s| served_origin(&s, port))
    {
        return Some(origin);
    }
    if !remote {
        return None;
    }
    let name = cli(&["status", "--json"]).and_then(|s| dns_name(&s))?;
    Some(format!("http://{name}:{port}"))
}

fn cli(args: &[&str]) -> Option<Value> {
    platform::TAILSCALE.iter().find_map(|command| {
        let out = std::process::Command::new(command)
            .args(args)
            .output()
            .ok()?;
        out.status.success().then_some(())?;
        serde_json::from_slice(&out.stdout).ok()
    })
}

fn dns_name(status: &Value) -> Option<String> {
    let name = status["Self"]["DNSName"].as_str()?.trim_end_matches('.');
    (!name.is_empty()).then(|| name.to_owned())
}

fn served_origin(serve: &Value, port: u16) -> Option<String> {
    let targets = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let (address, _) = serve["Web"].as_object()?.iter().find(|(_, site)| {
        site["Handlers"]["/"]["Proxy"]
            .as_str()
            .is_some_and(|proxy| {
                targets
                    .iter()
                    .any(|t| proxy.trim_end_matches('/').ends_with(t.as_str()))
            })
    })?;
    Some(format!(
        "https://{}",
        address.strip_suffix(":443").unwrap_or(address)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_the_serve_address_that_proxies_to_worki() {
        let serve = json!({ "Web": {
            "box.tail1.ts.net:8443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:3000" } } },
            "box.tail1.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:7340" } } },
        }});
        assert_eq!(
            served_origin(&serve, 7340).as_deref(),
            Some("https://box.tail1.ts.net")
        );
        assert_eq!(
            served_origin(&serve, 3000).as_deref(),
            Some("https://box.tail1.ts.net:8443")
        );
        assert_eq!(served_origin(&serve, 9999), None);
        assert_eq!(served_origin(&json!({}), 7340), None);
    }

    #[test]
    fn reads_this_computers_name() {
        let status = json!({ "Self": { "DNSName": "box.tail1.ts.net." } });
        assert_eq!(dns_name(&status).as_deref(), Some("box.tail1.ts.net"));
        assert_eq!(dns_name(&json!({ "Self": { "DNSName": "" } })), None);
    }
}
