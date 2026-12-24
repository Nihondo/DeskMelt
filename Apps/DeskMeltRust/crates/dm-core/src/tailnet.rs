//! `DMTransport/TailscaleStatus.swift` and the decision of `TailnetAuthorizer`: only devices of the Tailscale user this
//! computer belongs to may connect, unless the server allows other users. The server runs the CLI and caches results.

use serde::Deserialize;

#[derive(Deserialize)]
struct SelfStatus {
    #[serde(rename = "Self")]
    this: Option<SelfNode>,
}

#[derive(Deserialize)]
struct SelfNode {
    #[serde(rename = "UserID")]
    user_id: i64,
    #[serde(rename = "DNSName")]
    dns_name: Option<String>,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Whois {
    #[serde(rename = "UserProfile")]
    user_profile: Profile,
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "ID")]
    id: i64,
    #[serde(rename = "LoginName")]
    login_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailscaleUser {
    pub id: i64,
    pub login_name: String,
}

// parity: P-tailscale-status
/// The Tailscale user this computer is logged in as, from `tailscale status --json`; None when logged out.
pub fn self_user_id(status_json: &[u8]) -> serde_json::Result<Option<i64>> {
    Ok(serde_json::from_slice::<SelfStatus>(status_json)?.this.map(|node| node.user_id))
}

/// How clients reach this computer over the tailnet: its MagicDNS name without the trailing dot, else its first IPv4
/// address (`TailscaleStatus.selfAddress`). None when Tailscale is not logged in.
pub fn self_address(status_json: &[u8]) -> serde_json::Result<Option<String>> {
    let Some(node) = serde_json::from_slice::<SelfStatus>(status_json)?.this else { return Ok(None) };
    if let Some(name) = node.dns_name.as_deref().map(|name| name.trim_matches('.')).filter(|name| !name.is_empty()) {
        return Ok(Some(name.to_string()));
    }
    let addresses = node.addresses.unwrap_or_default();
    Ok(addresses.iter().find(|address| !address.contains(':')).or(addresses.first()).cloned())
}

/// The Tailscale user owning a peer, from `tailscale whois --json <address>`.
pub fn whois_user(whois_json: &[u8]) -> serde_json::Result<TailscaleUser> {
    let profile = serde_json::from_slice::<Whois>(whois_json)?.user_profile;
    Ok(TailscaleUser { id: profile.id, login_name: profile.login_name.unwrap_or_default() })
}

/// `Err` carries the message sent to the client.
pub fn decide(own_user_id: i64, peer: &TailscaleUser) -> Result<(), String> {
    if peer.id == own_user_id {
        Ok(())
    } else {
        Err(format!(
            "This computer only accepts devices of its own Tailscale user ({} is not allowed).",
            peer.login_name
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_user_ids() {
        let status = br#"{"Self": {"DNSName": "pc.ts.net.", "OS": "windows", "Online": true, "UserID": 1000000000000001}, "Peer": {}}"#;
        assert_eq!(self_user_id(status).unwrap(), Some(1000000000000001));
        let whois = br#"{"Node": {"Name": "imac.ts.net.", "User": 1000000000000001}, "UserProfile": {"ID": 1000000000000001, "LoginName": "a@example.com"}, "CapMap": null}"#;
        let user = whois_user(whois).unwrap();
        assert_eq!(user, TailscaleUser { id: 1000000000000001, login_name: "a@example.com".into() });
        assert_eq!(self_user_id(br#"{"Peer": null}"#).unwrap(), None);
        assert!(self_user_id(b"not json").is_err());
    }

    #[test]
    fn reads_own_address() {
        let named = br#"{"Self": {"DNSName": "m4.ts.net.", "UserID": 1, "TailscaleIPs": ["100.64.0.2"]}}"#;
        assert_eq!(self_address(named).unwrap().as_deref(), Some("m4.ts.net"));
        let unnamed = br#"{"Self": {"DNSName": "", "UserID": 1, "TailscaleIPs": ["fd7a::2", "100.64.0.2"]}}"#;
        assert_eq!(self_address(unnamed).unwrap().as_deref(), Some("100.64.0.2"));
        assert_eq!(self_address(br#"{"Peer": null}"#).unwrap(), None);
        assert!(self_address(b"not json").is_err());
    }

    #[test]
    fn allows_only_the_own_user() {
        let peer = TailscaleUser { id: 7, login_name: "b@example.com".into() };
        assert!(decide(7, &peer).is_ok());
        assert!(decide(8, &peer).unwrap_err().contains("b@example.com"));
    }
}
