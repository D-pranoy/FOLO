//! Client connect codes (docs/specs/pairing-and-connect.md#client-connect-code):
//! the `folo://connect` link that gives a client its key and this
//! controller's addresses. The code holds the key, so it is wiped from
//! memory when dropped and never logged.

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use zeroize::Zeroizing;

use crate::invite::MAX_NAME;

/// The longest code (`IssuedClient.connect_code` in specs/schema/api.json).
pub const MAX_CODE: usize = 2048;

/// The code for a client with `key`, holding as many of the `addresses`
/// (`host:port`, in the order to try them) as fit in [`MAX_CODE`].
#[must_use]
pub fn code(name: &str, addresses: &[String], key: &str, controller_id: &str) -> Zeroizing<String> {
    let name: String = name.chars().take(MAX_NAME).collect();
    let name = utf8_percent_encode(&name, NON_ALPHANUMERIC).to_string();
    let mut addresses = addresses;
    loop {
        let code = Zeroizing::new(format!(
            "folo://connect?v=1&n={name}&a={}&k={key}&f={controller_id}",
            addresses.join(",")
        ));
        match addresses.split_last() {
            Some((_, fewer)) if code.len() > MAX_CODE => addresses = fewer,
            _ => return code,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_holds_the_fields_of_the_specification() {
        let addresses = ["tv.local:8777".to_owned(), "[fd00::1]:8777".to_owned()];
        assert_eq!(
            code(
                "Living room & TV",
                &addresses,
                "folo_c_x",
                "k3xq2mfaq7tc4pzr"
            )
            .as_str(),
            "folo://connect?v=1&n=Living%20room%20%26%20TV&a=tv.local:8777,[fd00::1]:8777\
             &k=folo_c_x&f=k3xq2mfaq7tc4pzr"
        );
    }

    #[test]
    fn a_long_code_drops_its_last_addresses() {
        let addresses: Vec<String> = (0..32)
            .map(|i| format!("{}{i:02}:8777", "h".repeat(200)))
            .collect();
        let code = code(&"ü".repeat(80), &addresses, "folo_c_x", "id");
        assert!(code.len() <= MAX_CODE);
        assert!(code.contains(&addresses[0]) && !code.contains(&addresses[31]));
        assert!(code.ends_with("&k=folo_c_x&f=id"));
    }
}
