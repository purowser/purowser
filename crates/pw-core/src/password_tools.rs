//! Tools around the user's saved passwords that need no platform: a strong password for a sign-up field, and reading
//! passwords exported from another browser or password manager as CSV.

use ring::rand::{SecureRandom, SystemRandom};

/// Letters and digits that can't be mistaken for one another (no 0/O, 1/l/I).
const ALPHABET: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const GROUPS: usize = 4;
const GROUP_LEN: usize = 5;

/// A strong password: four groups of five letters and digits joined by hyphens (`ab3Kd-...`), about 115 bits, with
/// at least one lowercase letter, one uppercase letter and one digit (sites often ask for each). `None` only if the
/// system's random source fails.
pub fn generate() -> Option<String> {
    let rng = SystemRandom::new();
    loop {
        let mut bytes = [0u8; GROUPS * GROUP_LEN * 2];
        rng.fill(&mut bytes).ok()?;
        if let Some(p) = from_random(&bytes) {
            return Some(p);
        }
    }
}

/// The password from random bytes (two per character; values that would bias the pick are skipped), or `None` when
/// they don't give enough characters or the mix of kinds.
fn from_random(bytes: &[u8]) -> Option<String> {
    let n = ALPHABET.len() as u16;
    // The largest multiple of n under 65536: values at or above it are skipped, so every character is equally likely.
    let limit = u16::MAX - (u16::MAX % n);
    let chars: Vec<char> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .filter(|v| *v < limit)
        .map(|v| ALPHABET[(v % n) as usize] as char)
        .take(GROUPS * GROUP_LEN)
        .collect();
    if chars.len() < GROUPS * GROUP_LEN
        || !chars.iter().any(char::is_ascii_lowercase)
        || !chars.iter().any(char::is_ascii_uppercase)
        || !chars.iter().any(char::is_ascii_digit)
    {
        return None;
    }
    Some(
        chars
            .chunks(GROUP_LEN)
            .map(|g| g.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("-"),
    )
}

/// One password read from an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// The site, as saved passwords name it (`site_notes::site_of`).
    pub site: String,
    pub username: String,
    pub password: String,
}

/// What reading an export gave.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Import {
    /// One per site and username (a later row for the same pair wins).
    pub passwords: Vec<Imported>,
    /// Rows left out: no web address (an app's or a note's), or no password.
    pub skipped: usize,
}

/// Column names exports use, compared without case, spaces or underscores.
const URL_COLUMNS: &[&str] = &[
    "url", "loginuri", "website", "weburl", "loginurl", "address", "origin",
];
const USER_COLUMNS: &[&str] = &[
    "username",
    "loginusername",
    "login",
    "user",
    "email",
    "account",
];
const PASSWORD_COLUMNS: &[&str] = &["password", "loginpassword"];

fn column(header: &[String], names: &[&str]) -> Option<usize> {
    let norm = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    // In the order of `names`: the most specific name first.
    names
        .iter()
        .find_map(|n| header.iter().position(|h| norm(h) == *n))
}

/// Reads a CSV export: a header row naming the columns, then one row per password. The address, username and
/// password columns are found by their names; other columns are ignored.
pub fn read_csv(text: &str) -> Result<Import, String> {
    let rows = parse_csv(text.strip_prefix('\u{feff}').unwrap_or(text));
    let mut rows = rows.into_iter().filter(|r| r.iter().any(|f| !f.is_empty()));
    let header = rows.next().ok_or("the file is empty")?;
    let url = column(&header, URL_COLUMNS).ok_or("no column of web addresses (url)")?;
    let password = column(&header, PASSWORD_COLUMNS).ok_or("no column of passwords")?;
    let user = column(&header, USER_COLUMNS);
    let mut out = Import::default();
    for row in rows {
        let field = |i: usize| row.get(i).map(|s| s.trim()).unwrap_or_default();
        let site = crate::site_notes::site_of(field(url));
        let pw = row.get(password).map(String::as_str).unwrap_or_default();
        let (Some(site), false) = (site, pw.is_empty()) else {
            out.skipped += 1;
            continue;
        };
        let username = user.map(field).unwrap_or_default().to_string();
        out.passwords
            .retain(|p| !(p.site == site && p.username == username));
        out.passwords.push(Imported {
            site,
            username,
            password: pw.to_string(),
        });
    }
    Ok(out)
}

/// RFC 4180 CSV: fields split by commas, rows by CR LF or LF; a field in double quotes may hold commas, line breaks
/// and doubled quotes.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_passwords_are_strong_and_differ() {
        let a = generate().unwrap();
        let b = generate().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), GROUPS * GROUP_LEN + GROUPS - 1);
        let groups: Vec<&str> = a.split('-').collect();
        assert_eq!(groups.len(), GROUPS);
        assert!(groups.iter().all(|g| g.len() == GROUP_LEN));
        assert!(a.chars().any(|c| c.is_ascii_uppercase()));
        assert!(a.chars().any(|c| c.is_ascii_lowercase()));
        assert!(a.chars().any(|c| c.is_ascii_digit()));
        assert!(!a.chars().any(|c| "0O1lI".contains(c)));
    }

    #[test]
    fn a_password_needs_every_kind_of_character() {
        // All bytes zero: every character is the first letter, lowercase only.
        assert_eq!(from_random(&[0u8; 40]), None);
        // Too few bytes for twenty characters.
        assert_eq!(from_random(&[7u8; 10]), None);
    }

    #[test]
    fn reads_the_common_export_layouts() {
        // name,url,username,password(,note)
        let a = read_csv(
            "name,url,username,password,note\r\nMail,https://mail.example.com/login,ana,s3cret,\r\n",
        )
        .unwrap();
        assert_eq!(
            a.passwords,
            vec![Imported {
                site: "mail.example.com".into(),
                username: "ana".into(),
                password: "s3cret".into()
            }]
        );
        // Title,URL,Username,Password,Notes,OTPAuth
        let b = read_csv(
            "Title,URL,Username,Password,Notes,OTPAuth\nShop,https://www.shop.example/,bo,pw1,,\n",
        )
        .unwrap();
        assert_eq!(b.passwords[0].site, "shop.example");
        // folder,favorite,type,name,notes,fields,reenable,login_uri,login_username,login_password,login_totp
        let c = read_csv(
            "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,login,Bank,,,0,https://bank.example/in,cy,\"p,w\"\"x\",\n",
        )
        .unwrap();
        assert_eq!(c.passwords[0].password, "p,w\"x");
        assert_eq!(c.passwords[0].username, "cy");
    }

    #[test]
    fn rows_without_a_web_address_or_password_are_skipped() {
        let r = read_csv(
            "url,username,password\nandroid://app,dee,x\nhttps://a.example,,\nhttps://a.example,eve,y\n",
        )
        .unwrap();
        assert_eq!(r.skipped, 2);
        assert_eq!(r.passwords.len(), 1);
    }

    #[test]
    fn the_last_row_for_a_site_and_username_wins() {
        let r =
            read_csv("url,username,password\nhttps://a.example,f,old\nhttps://a.example/x,f,new\n")
                .unwrap();
        assert_eq!(r.passwords.len(), 1);
        assert_eq!(r.passwords[0].password, "new");
    }

    #[test]
    fn a_file_without_the_columns_is_refused() {
        assert!(read_csv("").is_err());
        assert!(read_csv("name,username\nx,y\n").is_err());
        assert!(read_csv("url,username\nhttps://a.example,y\n").is_err());
    }

    #[test]
    fn quoted_fields_hold_line_breaks() {
        let rows = parse_csv("a,\"b\nc\",d\ne,f,g");
        assert_eq!(rows, vec![vec!["a", "b\nc", "d"], vec!["e", "f", "g"]]);
    }
}
