//! Steps that can't be taken back: a click on a button whose name says it sends, posts, buys or deletes. The host
//! holds such a click until the caller has seen what would go out (`needs_confirmation`), for every client: an
//! agent's script as much as the MCP server, which shows the same thing first in its own words.

/// Words on buttons whose click can't be taken back (several languages): send, post, buy, pay, delete.
pub const GOES_OUT: [&str; 26] = [
    "send", "post", "tweet", "reply", "publish", "share", "buy", "order", "pay", "checkout",
    "delete", "submit", "gönder", "paylaş", "yayınla", "yanıtla", "satın", "sipariş", "öde", "sil",
    "senden", "kaufen", "envoyer", "publier", "enviar", "comprar",
];

/// Whether a button's name says its click sends, posts, buys or deletes.
pub fn goes_out(role: &str, name: &str) -> bool {
    if !matches!(role, "button" | "link" | "menuitem") {
        return false;
    }
    let name = name.to_lowercase();
    name.split(|c: char| !c.is_alphanumeric()).any(|w| {
        !w.is_empty()
            && GOES_OUT
                .iter()
                .any(|g| w == *g || (g.len() > 4 && w.starts_with(g)))
    })
}

/// The key a confirmed click carries: the page, the button and what its form holds, so a confirmation is for what
/// was shown and nothing else (a field changed since asks again).
pub fn confirm_key(page: &str, button: u32, fields: &str) -> String {
    // FNV-1a: stable across builds and platforms, no dependency.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in page
        .bytes()
        .chain(button.to_le_bytes())
        .chain(fields.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("c:{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_words() {
        assert!(goes_out("button", "Send"));
        assert!(goes_out("button", "Place order"));
        assert!(goes_out("link", "Checkout now"));
        assert!(!goes_out("button", "Search"));
        assert!(!goes_out("textbox", "Send"));
    }

    #[test]
    fn key_follows_contents() {
        let a = confirm_key("p1", 7, "To: a@b.example");
        assert_eq!(a, confirm_key("p1", 7, "To: a@b.example"));
        assert_ne!(a, confirm_key("p1", 7, "To: c@d.example"));
        assert_ne!(a, confirm_key("p1", 8, "To: a@b.example"));
    }
}
