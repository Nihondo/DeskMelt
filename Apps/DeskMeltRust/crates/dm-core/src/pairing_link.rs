//! `DMTransport/PairingLink.swift`: what the server's QR code carries so that a client can add the server without
//! typing: `deskmelt://pair?host=<host>&port=<port>&code=<code>[&name=<name>]`.

const SCHEME: &str = "deskmelt";
const ACTION: &str = "pair";

// parity: P-pairing-link
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingLink {
    pub host: String,
    pub port: u16,
    pub code: String,
    /// Only for people; the server names itself in `helloAck`.
    pub name: Option<String>,
}

impl PairingLink {
    /// Query values are percent-encoded except for RFC 3986's unreserved characters, so `&`, `=` and non-ASCII text in
    /// a server name cannot break the URL.
    pub fn url(&self) -> String {
        let mut url = format!(
            "{SCHEME}://{ACTION}?host={}&port={}&code={}",
            encode(&self.host),
            self.port,
            encode(&self.code)
        );
        if let Some(name) = &self.name {
            url.push_str("&name=");
            url.push_str(&encode(name));
        }
        url
    }

    /// None unless `text` is a DeskMelt pairing URL with a host, a port (1...65535) and a code.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, rest) = text.split_once("://")?;
        let (action, query) = rest.split_once('?')?;
        if !scheme.eq_ignore_ascii_case(SCHEME) || action != ACTION {
            return None;
        }
        let pairs: Vec<(&str, String)> =
            query.split('&').filter_map(|pair| pair.split_once('=')).map(|(key, value)| (key, decode(value))).collect();
        let value = |key: &str| pairs.iter().find(|(name, _)| *name == key).map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
        let port = value("port")?.parse::<u16>().ok().filter(|port| *port != 0)?;
        Some(Self { host: value("host")?, port, code: value("code")?, name: value("name") })
    }
}

fn encode(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok());
        match escaped {
            Some(byte) => {
                result.push(byte);
                index += 3;
            }
            None => {
                result.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&result).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_field() {
        let link = PairingLink {
            host: "imac.tailnet.ts.net".into(),
            port: 7000,
            code: "7KQ2-M9XD-4R1F-ZB0C".into(),
            name: Some("iMac & 書斎".into()),
        };
        let url = link.url();
        assert_eq!(
            url,
            "deskmelt://pair?host=imac.tailnet.ts.net&port=7000&code=7KQ2-M9XD-4R1F-ZB0C&name=iMac%20%26%20%E6%9B%B8%E6%96%8E"
        );
        assert_eq!(PairingLink::parse(&url), Some(link));
    }

    #[test]
    fn name_is_optional() {
        let link = PairingLink { host: "100.64.0.1".into(), port: 7000, code: "AAAA".into(), name: None };
        assert_eq!(link.url(), "deskmelt://pair?host=100.64.0.1&port=7000&code=AAAA");
        assert_eq!(PairingLink::parse("deskmelt://pair?host=100.64.0.1&port=7000&code=AAAA"), Some(link));
    }

    #[test]
    fn tolerates_surrounding_whitespace_and_case() {
        assert_eq!(PairingLink::parse("  DeskMelt://pair?host=h&port=1&code=c\n").unwrap().host, "h");
    }

    #[test]
    fn rejects_anything_else() {
        for text in [
            "https://pair?host=h&port=1&code=c",
            "deskmelt://other?host=h&port=1&code=c",
            "deskmelt://pair?port=1&code=c",
            "deskmelt://pair?host=h&port=1",
            "deskmelt://pair?host=h&port=0&code=c",
            "deskmelt://pair?host=h&port=70000&code=c",
            "deskmelt://pair?host=h&port=x&code=c",
            "deskmelt://pair?host=&port=1&code=c",
            "just some text",
        ] {
            assert_eq!(PairingLink::parse(text), None, "{text}");
        }
    }
}
