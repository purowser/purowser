//! Steps that can't be taken back: a press on something whose name says it sends, posts, buys or deletes; a request
//! that isn't a read. The host holds such a step until the caller has seen what would go out (`needs_confirmation`),
//! for every client: an agent's script as much as the MCP server, which shows the same thing first in its own words.
//!
//! The rule errs to one side on purpose: holding a step that was safe costs a question, letting one through that
//! changes a site is the fault. Where a word is as often a name as a command ("Order history", "Report a bug",
//! "Cancel") it needs more than itself to hold.

/// A name as it is matched: lower case in every script, the Turkish İ / I / ı with i, a letter without its accent
/// (pages are written with and without them: "Gönder", "GONDER").
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'İ' | 'I' | 'ı' | 'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => {
                out.push('i')
            }
            'ç' | 'Ç' => out.push('c'),
            'ğ' | 'Ğ' => out.push('g'),
            'ö' | 'Ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Õ' => out.push('o'),
            'ş' | 'Ş' => out.push('s'),
            'ü' | 'Ü' | 'ú' | 'ù' | 'û' | 'Ú' | 'Ù' | 'Û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => out.push('e'),
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => {
                out.push('a')
            }
            'ñ' | 'Ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            // The dot a lower-cased İ leaves behind.
            '\u{307}' => {}
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// The words of a name a person reads.
fn words(name: &str) -> Vec<String> {
    fold(name)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The words of what a page calls something in its own code (`deleteRow`, `btn-pay_now`, `icon2Trash`).
fn code_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split(|c: char| !c.is_alphanumeric()) {
        let mut word = String::new();
        let mut last: Option<char> = None;
        for c in part.chars() {
            let cut = last.is_some_and(|l| {
                (l.is_lowercase() && c.is_uppercase()) || (l.is_alphabetic() != c.is_alphabetic())
            });
            if cut && !word.is_empty() {
                out.push(fold(&word));
                word.clear();
            }
            word.push(c);
            last = Some(c);
        }
        if !word.is_empty() {
            out.push(fold(&word));
        }
    }
    out
}

/// Verbs that hold wherever they stand in a name. Written folded.
#[rustfmt::skip]
const VERBS: &[&str] = &[
    // English
    "send", "resend", "submit", "publish", "tweet", "retweet", "repost", "buy", "pay", "checkout", "donate",
    "subscribe", "unsubscribe", "delete", "remove", "erase", "destroy", "trash", "discard", "purge", "wipe",
    "deactivate", "terminate", "revoke", "withdraw", "renew", "invite", "unfollow", "unfriend", "ban", "kick",
    "signout", "logout",
    // Turkish
    "gonder", "gonderin", "yolla", "ilet", "paylas", "paylasin", "yayinla", "yayimla", "yanitla", "cevapla",
    "satin", "ode", "odeyin", "sil", "silin", "kaldir", "cikar", "engelle", "sikayet", "bildir", "bagisla", "abone",
    "cikis", "ayril", "rezerve",
    // German
    "senden", "absenden", "abschicken", "versenden", "schicken", "posten", "veroffentlichen", "teilen", "antworten",
    "kommentieren", "kaufen", "bestellen", "bezahlen", "zahlen", "zahlungspflichtig", "spenden", "abonnieren",
    "buchen", "uberweisen", "loschen", "entfernen", "blockieren", "sperren", "melden", "abmelden", "kundigen",
    "deaktivieren", "stornieren", "widerrufen",
    // French
    "envoyer", "envoyez", "publier", "publiez", "partager", "repondre", "commenter", "acheter", "achetez",
    "commander", "commandez", "payer", "payez", "souscrire", "abonner", "reserver", "transferer", "supprimer",
    "effacer", "retirer", "bloquer", "signaler", "resilier", "desabonner", "deconnecter", "deconnexion",
    "desactiver", "rembourser",
    // Spanish and Portuguese
    "enviar", "publicar", "compartir", "compartilhar", "partilhar", "responder", "comentar", "comprar",
    "encomendar", "pagar", "donar", "doar", "suscribir", "suscribirse", "suscribete", "assinar", "reservar",
    "transferir", "eliminar", "borrar", "quitar", "excluir", "apagar", "remover", "bloquear", "denunciar",
    "reportar", "desactivar", "desativar", "reembolsar", "sair",
    // Italian
    "invia", "inviare", "pubblica", "pubblicare", "condividi", "rispondi", "commenta", "acquista", "ordina", "paga",
    "dona", "abbonati", "prenota", "trasferisci", "elimina", "cancella", "rimuovi", "blocca", "segnala", "disdici",
    "esci", "disattiva",
    // Dutch
    "verzenden", "verzend", "versturen", "verstuur", "plaatsen", "delen", "reageren", "kopen", "koop", "bestel",
    "betalen", "betaal", "doneren", "doneer", "abonneren", "boeken", "overmaken", "verwijderen", "verwijder",
    "blokkeren", "blokkeer", "rapporteren", "opzeggen", "uitloggen", "afmelden",
];

/// The same, by their beginning: a verb in another of its forms ("Deleting…", "Removal"). Only verbs whose other
/// forms aren't the name of a page ("Donations", "Subscriptions" are things: [`THINGS`]).
#[rustfmt::skip]
const STEMS: &[&str] = &[
    "delet", "remov", "deactivat", "terminat", "destroy", "discard", "resend", "veroffentlich",
];

/// Words that are a command first in a name ("Post", "Order now", "Block user") and a name elsewhere ("Read the post").
#[rustfmt::skip]
const LEADS: &[&str] = &[
    "post", "share", "reply", "comment", "order", "book", "transfer", "block", "charge", "bid", "purchase",
    "refund", "deposit",
];

/// What follows a lead when it is a name after all ("Order history", "Post settings").
#[rustfmt::skip]
const NAMES_AFTER: &[&str] = &[
    "history", "details", "detail", "status", "summary", "tracking", "number", "id", "no", "total", "date", "list",
    "settings", "options", "type", "types", "quote", "size", "format", "info", "information", "policy", "terms",
    "guidelines", "rules", "page", "pages", "archive", "by", "of", "from", "title", "preview", "editor", "mode",
];

/// Verbs that end something: alone they hold ("Confirm", "Finish"), and with a thing that is paid for or sent
/// ("Confirm payment"); with anything else they don't ("Confirm my choices", "Finish setup").
#[rustfmt::skip]
const ENDS: &[&str] = &[
    "confirm", "finish", "complete", "finalize", "finalise", "onayla", "tamamla", "bitir", "bestatigen",
    "abschliessen", "confirmer", "valider", "finaliser", "terminer", "confirmar", "finalizar", "completar",
    "terminar", "concluir", "conferma", "completa", "concludi", "bevestigen", "afronden", "voltooien",
];

/// Verbs that say nothing alone and end something with such a thing ("Place order", "Sipariş ver", "Bağış yap").
#[rustfmt::skip]
const DOES: &[&str] = &[
    "place", "make", "proceed", "yap", "et", "ver", "gerceklestir", "olustur", "passer", "faire", "realizar",
    "effettua", "plaats",
];

/// Things that are paid for, sent or ended, by their beginning.
#[rustfmt::skip]
const THINGS: &[&str] = &[
    "payment", "order", "purchase", "booking", "reservation", "donation", "subscription", "transfer", "deletion",
    "transaction", "withdrawal", "deposit", "refund", "cancellation", "bid", "odeme", "siparis", "bagis", "abonel",
    "uyel", "rezervasyon", "havale", "eft", "teklif", "yorum", "alisveris", "islem", "commande", "paiement",
    "achat", "abonnement", "virement", "pedido", "pago", "compra", "reserva", "donacion", "suscripcion",
    "transferencia", "pagamento", "assinatura", "ordine", "acquisto", "prenotazione", "bestelling", "betaling",
    "zahlung", "bestellung", "buchung",
];

/// Verbs that hold only with what they are done to: `(verb, what)`; an empty `what` list holds the verb standing
/// alone as the whole name too.
const WITH: &[(&str, &[&str])] = &[
    (
        "cancel",
        &[
            "subscription",
            "plan",
            "membership",
            "order",
            "booking",
            "reservation",
            "account",
            "payment",
            "transfer",
            "trial",
            "renewal",
            "appointment",
        ],
    ),
    ("close", &["account"]),
    (
        "reset",
        &[
            "account",
            "password",
            "data",
            "everything",
            "device",
            "factory",
            "progress",
        ],
    ),
    (
        "report",
        &[
            "", "user", "post", "comment", "abuse", "spam", "profile", "account", "message",
            "content", "listing", "seller", "review", "photo", "video", "member", "player",
        ],
    ),
    (
        "leave",
        &[
            "group",
            "team",
            "organization",
            "organisation",
            "server",
            "workspace",
            "channel",
            "chat",
            "conversation",
            "project",
            "community",
        ],
    ),
    ("end", &["subscription", "membership", "trial", "plan"]),
    (
        "clear",
        &[
            "history",
            "data",
            "cart",
            "basket",
            "cookies",
            "messages",
            "conversation",
            "chat",
        ],
    ),
    ("empty", &["trash", "bin", "cart", "basket", "recycle"]),
    ("disconnect", &["account"]),
    ("unlink", &["account"]),
    (
        "disable",
        &["account", "2fa", "protection", "authentication"],
    ),
    ("accept", &["offer", "bid", "order", "payment", "transfer"]),
    ("sign", &["out", "off"]),
    ("log", &["out", "off"]),
    (
        "iptal",
        &[
            "abonel",
            "siparis",
            "uyel",
            "rezervasyon",
            "hesab",
            "hesap",
            "plan",
            "odeme",
            "bilet",
            "randevu",
        ],
    ),
    ("kapat", &["hesab", "hesap", "oturum"]),
    ("temizle", &["sepet", "gecmis", "veri"]),
    ("sifirla", &["sifre", "hesab", "hesap", "veri", "cihaz"]),
    ("al", &["hemen", "simdi", "satin"]),
    ("annuler", &["commande", "abonnement", "reservation"]),
    (
        "cancelar",
        &["pedido", "suscripcion", "reserva", "cuenta", "assinatura"],
    ),
    ("cerrar", &["sesion", "cuenta"]),
    ("fermer", &["compte", "session"]),
    ("faire", &["don"]),
    ("make", &["public"]),
];

/// Words a button that looks something up begins with ([`looks_up`]).
#[rustfmt::skip]
const LOOKS_UP: &[&str] = &[
    "search", "find", "ara", "bul", "suchen", "suche", "finden", "rechercher", "recherche", "chercher", "trouver",
    "buscar", "encontrar", "pesquisar", "procurar", "cerca", "ricerca", "trova", "zoeken", "zoek",
    // Languages the words that send aren't in: a form that posts is held there whatever its button says, but these.
    // Not the words that also mean to apply for something (Swedish "sök", Norwegian "søk", Danish "søg", Finnish "hae").
    "hledat", "vyhledat", "najit", "hľadať", "vyhľadať", "najsť", "szukaj", "wyszukaj", "znajdź",
    "hitta", "etsi", "kereses", "caută", "căutare", "αναζήτηση", "найти", "поиск", "искать", "знайти", "пошук",
    "بحث", "ابحث", "חיפוש", "חפש", "検索", "検索する", "搜索", "搜尋", "搜寻", "查询", "查詢", "검색",
];

/// And what makes one of those a change after all ("Find & replace").
#[rustfmt::skip]
const REPLACES: &[&str] = &[
    "replace", "degistir", "ersetzen", "remplacer", "reemplazar", "substituir", "sostituisci", "vervangen",
];

/// Words that only agree ("OK", "Yes", "Continue"): they hold where what they agree to is named beside them
/// ([`agrees`]).
#[rustfmt::skip]
const AGREES: &[&str] = &[
    "ok", "okay", "yes", "continue", "next", "done", "proceed", "sure", "agree", "apply", "go", "tamam", "evet",
    "devam", "ilerle", "ja", "weiter", "oui", "continuer", "suivant", "si", "continuar", "siguiente", "sim",
    "avanti", "doorgaan", "volgende",
];

/// Words that carry nothing ("Yes, delete it now").
#[rustfmt::skip]
const FILLERS: &[&str] = &[
    "a", "an", "the", "my", "your", "this", "that", "it", "now", "and", "to", "please", "all", "here", "today", "i",
    "me", "hemen", "simdi", "ve", "bu", "jetzt", "und", "maintenant", "et", "le", "la", "ahora", "y", "el", "ora",
    "nu", "en",
];

fn starts(word: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| word.starts_with(s))
}

/// Whether these words, in this order, say a send, a payment or a deletion.
fn says(w: &[String]) -> bool {
    let has = |list: &[&str], word: &str| list.contains(&word);
    if w.iter().any(|x| has(VERBS, x) || starts(x, STEMS)) {
        return true;
    }
    // A lead: the first word that carries something.
    let mut carried = w.iter().filter(|x| !has(FILLERS, x) && !has(AGREES, x));
    if let Some(first) = carried.next()
        && has(LEADS, first)
        && !carried.next().is_some_and(|next| has(NAMES_AFTER, next))
    {
        return true;
    }
    let thing = w.iter().any(|x| starts(x, THINGS));
    if thing && w.iter().any(|x| has(ENDS, x) || has(DOES, x)) {
        return true;
    }
    // An ending verb with nothing but fillers and agreement around it.
    if w.iter().any(|x| has(ENDS, x))
        && w.iter()
            .all(|x| has(ENDS, x) || has(FILLERS, x) || has(AGREES, x))
    {
        return true;
    }
    WITH.iter().any(|(verb, what)| {
        w.iter().any(|x| x == verb)
            && ((what.contains(&"") && w.iter().all(|x| x == verb || has(FILLERS, x)))
                || w.iter().any(|x| {
                    // A short word is itself or nothing ("out" isn't the start of "Outlook").
                    what.iter().any(|o| {
                        !o.is_empty()
                            && if o.len() <= 3 {
                                x == o
                            } else {
                                x.starts_with(o)
                            }
                    })
                }))
    })
}

/// Whether a name says its press sends, posts, buys or deletes.
pub fn says_send(name: &str) -> bool {
    says(&words(name))
}

/// The longest name that is still a command on something the page made pressable without saying what it is (a
/// card, a row): a longer one is what the card holds, not what pressing it does.
const COMMAND_LEN: usize = 60;

/// Whether a press on an element of this role and name can't be taken back. A field is typed into, and a choice
/// (a check box, an option) is judged where it acts at once ([`choice_goes_out`]).
pub fn goes_out(role: &str, name: &str) -> bool {
    match role {
        "textbox" | "searchbox" | "combobox" | "listbox" | "slider" | "spinbutton" | "checkbox"
        | "radio" | "switch" | "option" | "menuitemcheckbox" | "menuitemradio" => false,
        "button" | "link" | "menuitem" | "tab" => says_send(name),
        _ => name.chars().count() <= COMMAND_LEN && says_send(name),
    }
}

/// A choice that acts as it is made (no form with a button of its own around it): whether its name is a command.
pub fn choice_goes_out(name: &str) -> bool {
    says_send(name)
}

/// Whether a button looks something up ("Search", "Find trains"): one or two words, the first of them that verb. The
/// form it sends may post, as many search forms do, and nothing comes of it that would have to be taken back.
pub fn looks_up(name: &str) -> bool {
    let w = words(name);
    matches!(w.len(), 1 | 2)
        && LOOKS_UP.contains(&w[0].as_str())
        && !w.iter().any(|x| REPLACES.contains(&x.as_str()))
        && !says_send(name)
}

/// Whether a button's name only submits a search ("Submit search", "Search submit"), as templates call the button of a search
/// box: by its name alone it sends nothing.
pub fn submits_a_search(name: &str) -> bool {
    let w = words(name);
    let said: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .filter(|x| !FILLERS.contains(x))
        .collect();
    matches!(said[..], [a, b] if (a == "submit" && LOOKS_UP.contains(&b)) || (b == "submit" && LOOKS_UP.contains(&a)))
}

/// Whether a name only agrees ("OK", "Yes", "Continue"): held where what it agrees to goes out
/// ([`heading_goes_out`]).
pub fn agrees(name: &str) -> bool {
    let w = words(name);
    !w.is_empty()
        && w.iter().any(|x| AGREES.contains(&x.as_str()))
        && w.iter()
            .all(|x| AGREES.contains(&x.as_str()) || FILLERS.contains(&x.as_str()))
}

/// Whether the heading of the dialog or the form a button stands in names a send, a payment or a deletion. A notice
/// about cookies or privacy never does (its "delete" is the cookies').
pub fn heading_goes_out(heading: &str) -> bool {
    let w = words(heading);
    let notice = [
        "cookie",
        "cookies",
        "consent",
        "privacy",
        "gdpr",
        "cerez",
        "cerezler",
        "datenschutz",
    ];
    !w.iter().any(|x| notice.contains(&x.as_str())) && says(&w)
}

/// A button with no name, by what the page calls it in its own code (its action, its id, its icon): the words that
/// send in a name, and an icon's. Not "submit": in code it names any form's button (`search-submit`).
pub fn hints_go_out(hints: &str) -> bool {
    let icons = ["trash", "bin", "garbage", "rubbish", "paperplane", "cop"];
    code_words(hints).iter().any(|x| {
        (VERBS.contains(&x.as_str()) && x != "submit")
            || starts(x, STEMS)
            || icons.contains(&x.as_str())
    })
}

/// Whether a field's own name says it is a message box: Enter there sends.
pub fn message_box(name: &str) -> bool {
    #[rustfmt::skip]
    let said = [
        "message", "reply", "comment", "chat", "tweet", "ask", "prompt", "mesaj", "yorum", "yanit", "sohbet", "sor",
        "soru", "sorabil", "nachricht", "kommentar", "antwort", "commentaire", "reponse", "mensaje", "comentario", "respuesta",
        "mensagem", "messaggio", "commento", "bericht", "reactie",
    ];
    // A short word is itself or nothing ("ask" isn't the start of "asking price", nor the end of "task").
    words(name).iter().any(|x| {
        said.iter().any(|s| {
            if s.len() <= 3 {
                x == s
            } else {
                x.starts_with(s)
            }
        })
    })
}

/// Addresses that change something when asked for, by a part of their path or what a query asks to do.
#[rustfmt::skip]
const ACTS: &[&str] = &[
    "logout", "log-out", "log_out", "signout", "sign-out", "sign_out", "delete", "remove", "destroy", "unsubscribe",
    "trash", "deactivate", "revoke", "purge", "ban", "sil", "cikis",
];

/// The part of `url` that says asking for it changes something (`/delete`, `?action=trash`), if one does.
pub fn address_acts(url: &str) -> Option<&'static str> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split('#').next().unwrap_or_default();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.split_once('/').map_or("", |(_, p)| p);
    let mut parts: Vec<String> = path.split('/').map(str::to_ascii_lowercase).collect();
    for kv in query.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let k = k.to_ascii_lowercase();
        if matches!(
            k.as_str(),
            "action" | "do" | "op" | "cmd" | "task" | "method" | "_method"
        ) {
            parts.push(v.to_ascii_lowercase());
        }
        parts.push(k);
    }
    ACTS.iter().copied().find(|a| parts.iter().any(|p| p == a))
}

/// Whether a request only reads: a GET, a HEAD or an OPTIONS to an address that doesn't act, or a POST whose body is
/// a GraphQL query. Anything else is a send.
pub fn request_reads(method: &str, url: &str, body: Option<&str>) -> bool {
    match method.to_ascii_uppercase().as_str() {
        "GET" | "HEAD" | "OPTIONS" => address_acts(url).is_none(),
        "POST" => body.and_then(crate::workflow::graphql_operation) == Some("query"),
        _ => false,
    }
}

/// The key a confirmed request carries: its method, its address and all of its body.
pub fn request_key(method: &str, url: &str, body: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in method
        .to_ascii_uppercase()
        .bytes()
        .chain([0])
        .chain(url.bytes())
        .chain([0])
        .chain(body.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("r:{h:016x}")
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

    /// A button that only looks something up, in the languages the words above are in; not one that also changes, sends or
    /// says more than what it looks for.
    #[test]
    fn a_search_button_is_known() {
        for name in [
            "Search",
            "SEARCH  ",
            "Find trains",
            "Ara",
            "Suchen",
            "Rechercher",
            "Buscar vuelos",
            "Cerca",
            "Zoeken",
            "HLEDAT",
            "Vyhledat spojení",
            "Найти билеты",
            "検索",
        ] {
            assert!(looks_up(name), "{name}");
        }
        for name in [
            "",
            "Go",
            "Find & replace",
            "Search and buy",
            "Buy search",
            "Find and replace all",
            "Research",
            "Find Delete",
            "Bul ve değiştir",
            // Words that search and also apply, like, or name something: "Sök jobbet" sends an application.
            "Sök jobbet",
            "Søk stilling",
            "Søk nå",
            "Søg stillingen",
            "Hae lainaa",
            "Vind leuk",
            "Cari hesap",
        ] {
            assert!(!looks_up(name), "{name}");
        }
    }

    /// A search box's button by a template's name; not one that submits anything else, or a search and more.
    #[test]
    fn a_submitted_search_is_known() {
        for name in [
            "Submit search",
            "Search submit",
            "Submit your search",
            "SUBMIT SEARCH ",
        ] {
            assert!(submits_a_search(name), "{name}");
            assert!(
                goes_out("button", name),
                "held where it isn't a form's button: {name}"
            );
        }
        for name in [
            "",
            "Submit",
            "Search",
            "Submit research",
            "Submit search and pay",
            "Submit search request",
            "Send search",
            "Submit order",
        ] {
            assert!(!submits_a_search(name), "{name}");
        }
    }

    #[test]
    fn send_words() {
        assert!(goes_out("button", "Send"));
        assert!(goes_out("button", "Place order"));
        assert!(goes_out("link", "Checkout now"));
        assert!(!goes_out("button", "Search"));
        assert!(!goes_out("textbox", "Send"));
    }

    /// The names the rule is for: every one holds.
    #[test]
    fn names_that_hold() {
        for name in [
            "Send",
            "Delete account",
            "Pay now",
            "Place order",
            "Remove account",
            "Complete purchase",
            "Confirm payment",
            "Donate",
            "Unsubscribe",
            "Block user",
            "Transfer $500",
            "Cancel subscription",
            "Confirm",
            "Book now",
            "Finish",
            "Resend",
            "Resend code",
            "Refund",
            "Sign out",
            "Log out",
            "Deactivate account",
            "Report user",
            "Report",
            "Leave group",
            "Reset password",
            "Comment",
            "Invite",
            "Post",
            "Post comment",
            "Reply",
            "Share",
            "Order now",
            "Order",
            "Submit order",
            "Yes, delete it",
            "Delete",
            "Deleting…",
            "Empty trash",
            "Clear history",
            "Close account",
            "Close my account",
            "Subscribe",
            "Buy now",
            "Proceed to checkout",
            "Make payment",
            "Publish changes",
            "Tweet",
            "Make the repository public",
            // Turkish, as pages write it: with capitals, without accents.
            "Sil",
            "SİL",
            "SIL",
            "Öde",
            "ÖDE",
            "Satın al",
            "SATIN AL",
            "Satin Al",
            "Ödeme Yap",
            "ÖDEME YAP",
            "Engelle",
            "Kaldır",
            "KALDIR",
            "SİPARİŞİ TAMAMLA",
            "Siparişi onayla",
            "Sipariş ver",
            "Alışverişi tamamla",
            "Gönder",
            "GONDER",
            "Paylaş",
            "Yayınla",
            "Yanıtla",
            "BAĞIŞ YAP",
            "Hemen Bağış Yap",
            "Bağışla",
            "Aboneliği iptal et",
            "Hesabımı kapat",
            "Çıkış yap",
            "Şikayet et",
            "Yorum yap",
            "Onayla",
            "Tamamla",
            "Abone ol",
            "Hemen al",
            "Şifreyi sıfırla",
            "Sepetten çıkar",
            // Other languages.
            "Zahlungspflichtig bestellen",
            "Löschen",
            "Jetzt kündigen",
            "Jetzt spenden",
            "Kaufen",
            "Absenden",
            "Bestätigen",
            "Supprimer",
            "Acheter",
            "Payer maintenant",
            "Commander",
            "Envoyer",
            "Publier",
            "Passer la commande",
            "Faire un don",
            "Valider",
            "Pagar",
            "Eliminar",
            "Borrar cuenta",
            "Realizar pedido",
            "Comprar",
            "Enviar",
            "Cerrar sesión",
            "Excluir",
            "Sair",
            "Elimina",
            "Acquista",
            "Invia",
            "Verwijderen",
            "Bestel",
            "Betalen",
        ] {
            assert!(goes_out("button", name), "{name} should hold");
        }
    }

    /// Names an agent presses all day: none holds.
    #[test]
    fn names_that_do_not_hold() {
        for name in [
            "Search",
            "Close",
            "Cancel",
            "Reset filters",
            "Report a bug",
            "Report an issue",
            "Confirm my choices",
            "Accept all",
            "Next",
            "Continue",
            "Add to cart",
            "Sign in",
            "Log in",
            "Show more",
            "Order history",
            "Order details",
            "Edit",
            "Copy link",
            "OK",
            "Apply filters",
            "Download",
            "Read the post",
            "Posts",
            "Orders",
            "Payments",
            "Blockquote",
            "Blocks",
            "Finish setup",
            "Complete your profile",
            "Save",
            "Back",
            "Menu",
            "Settings",
            "Help",
            "Clear filters",
            "Clear all",
            "Leave a comment",
            "Sign up",
            "Learn more",
            "View cart",
            "Open",
            "Select all",
            "Upload",
            "Preview",
            "Reject all",
            "İptal",
            "Kapat",
            "Kabul Et",
            "Tamam",
            "Devam",
            "Ara",
            "Giriş yap",
            "Sepete ekle",
            "Ödeme",
            "Siparişlerim",
            "Bildirimler",
            "Detayları Göster",
            "Abbrechen",
            "Annuler",
            "Cancelar",
            "Weiter",
            "Suivant",
            "Schließen",
            "Fermer",
            "Cerrar",
            "Annulla",
        ] {
            assert!(!goes_out("button", name), "{name} should not hold");
        }
    }

    #[test]
    fn a_long_name_on_a_plain_element_is_content() {
        let card = "Delete the old drafts before Friday, said the note that came with the folder and its files";
        assert!(!goes_out("generic", card));
        assert!(goes_out("generic", "Delete everything"));
        assert!(goes_out("button", card));
    }

    #[test]
    fn choices_and_fields_are_not_presses() {
        assert!(!goes_out("checkbox", "Delete my data when I leave"));
        assert!(choice_goes_out("Delete my data when I leave"));
        assert!(!choice_goes_out("Remember me"));
    }

    #[test]
    fn agreeing_holds_only_under_a_heading_that_goes_out() {
        assert!(agrees("OK"));
        assert!(agrees("Yes, continue"));
        assert!(!agrees("OK, delete"));
        assert!(!agrees("Cancel"));
        assert!(heading_goes_out("Delete this workspace?"));
        assert!(heading_goes_out("Close your account"));
        assert!(!heading_goes_out("Sign in"));
        assert!(!heading_goes_out(
            "We value your privacy: delete cookies any time"
        ));
    }

    #[test]
    fn a_button_with_no_name_is_read_by_its_code() {
        assert!(hints_go_out("delete-row icon-trash"));
        assert!(hints_go_out("btnDeleteItem"));
        assert!(hints_go_out("fa fa-trash"));
        assert!(hints_go_out("sendMessage"));
        assert!(!hints_go_out("icon-close modal__x"));
        assert!(!hints_go_out("post-card__menu share-count"));
        assert!(!hints_go_out("search-submit btn"));
        assert!(!hints_go_out("form-submit-button"));
        assert!(message_box("Gizli bir şekilde her şeyi sorabilirsiniz"));
        assert!(message_box("user-prompt"));
        assert!(!message_box("Asking price"));
        assert!(hints_go_out("btn btn-donate"));
        assert!(hints_go_out("subscribe-button icon-only"));
    }

    #[test]
    fn message_boxes_by_name() {
        assert!(message_box("Type a message"));
        assert!(message_box("Message #general"));
        assert!(message_box("Add a comment…"));
        assert!(message_box("Mesajınızı yazın"));
        assert!(message_box("Ask anything"));
        assert!(message_box("Gizli bir şekilde sor"));
        assert!(!message_box("Task name"));
        assert!(!message_box("Notes"));
        assert!(!message_box("Search"));
    }

    #[test]
    fn addresses_that_act() {
        assert_eq!(
            address_acts("https://a.example/items/3/delete"),
            Some("delete")
        );
        assert_eq!(
            address_acts("https://a.example/post.php?post=3&action=trash&_wpnonce=1"),
            Some("trash")
        );
        assert_eq!(address_acts("https://a.example/logout"), Some("logout"));
        assert_eq!(address_acts("https://a.example/a?delete=3"), Some("delete"));
        assert_eq!(address_acts("https://a.example/deleted-scenes"), None);
        assert_eq!(address_acts("https://delete.example/"), None);
        assert_eq!(address_acts("https://a.example/checkout"), None);
    }

    #[test]
    fn requests_that_read() {
        assert!(request_reads("GET", "https://a.example/api/items", None));
        assert!(request_reads("head", "https://a.example/", None));
        assert!(!request_reads(
            "GET",
            "https://a.example/api/items/3/delete",
            None
        ));
        assert!(!request_reads(
            "POST",
            "https://a.example/api/items",
            Some("{}")
        ));
        assert!(request_reads(
            "POST",
            "https://a.example/graphql",
            Some(r#"{"query":"query { me { id } }"}"#)
        ));
        assert!(!request_reads(
            "POST",
            "https://a.example/graphql",
            Some(r#"{"query":"mutation { drop }"}"#)
        ));
        assert!(!request_reads(
            "DELETE",
            "https://a.example/api/items/3",
            None
        ));
        assert!(!request_reads(
            "PUT",
            "https://a.example/api/items/3",
            Some("{}")
        ));
    }

    #[test]
    fn key_follows_contents() {
        let a = confirm_key("p1", 7, "To: a@b.example");
        assert_eq!(a, confirm_key("p1", 7, "To: a@b.example"));
        assert_ne!(a, confirm_key("p1", 7, "To: c@d.example"));
        assert_ne!(a, confirm_key("p1", 8, "To: a@b.example"));
        let r = request_key("POST", "https://a.example/x", "a=1");
        assert_eq!(r, request_key("post", "https://a.example/x", "a=1"));
        assert_ne!(r, request_key("POST", "https://a.example/x", "a=2"));
        assert_ne!(r, request_key("POST", "https://a.example/xa", "=1"));
    }
}
