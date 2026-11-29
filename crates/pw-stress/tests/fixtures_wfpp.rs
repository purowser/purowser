//! The workflow++ fixture pages answer as their tests expect: no app needed.

use std::io::{Read, Write};

use pw_stress::fixtures::Fixtures;

/// A GET on the fixture server: (status line, headers and body as text).
fn get(fx: &Fixtures, path: &str) -> (String, String) {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", fx.port())).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (status, rest) = out.split_once("\r\n").unwrap();
    (status.to_string(), rest.to_string())
}

#[test]
fn items_lists_and_odd_ones() {
    let fx = Fixtures::start();
    let (st, body) = get(&fx, "/wfpp/list?n=3&variant=odd7");
    assert!(st.contains("200"), "{st}");
    assert!(body.contains("/wfpp/item/3?variant=odd7"));
    let (_, item) = get(&fx, "/wfpp/item/2");
    assert!(item.contains("<h1 id=name>Item 2</h1>") && item.contains("class=price>$16.00"));
    assert!(get(&fx, "/wfpp/item/4").1.contains("out of stock"));
    assert!(
        !get(&fx, "/wfpp/item/7?variant=odd7")
            .1
            .contains("class=price")
    );
    assert!(
        get(&fx, "/wfpp/item/3?variant=odd3")
            .1
            .contains("class=cost>19 TL")
    );
    assert!(
        get(&fx, "/wfpp/item/5?variant=gone5")
            .1
            .contains("Not found")
    );
    assert!(
        get(&fx, "/wfpp/api/item/2")
            .1
            .contains(r#""price":"$16.00""#)
    );
    assert!(
        !get(&fx, "/wfpp/api/item/7?variant=odd7")
            .1
            .contains("price")
    );
    assert!(get(&fx, "/wfpp/save/item/1").1.contains("id=save"));
}

#[test]
fn side_effects_limits_and_busy_pages() {
    let fx = Fixtures::start();
    get(&fx, "/wfpp/like?id=1");
    assert!(get(&fx, "/wfpp/likes").1.contains(r#""likes":"#));
    let statuses: Vec<String> = (0..7)
        .map(|i| get(&fx, &format!("/wfpp/limited/item/{}", i + 1)).0)
        .collect();
    assert!(
        statuses[..5].iter().all(|s| s.contains("200")),
        "{statuses:?}"
    );
    let (last, headers) = get(&fx, "/wfpp/limited/item/7");
    assert!(
        last.contains("429") && headers.contains("Retry-After: 1"),
        "{last}"
    );
    let (first, headers) = get(&fx, "/wfpp/busy/item/9?fail=1&k=unit");
    assert!(
        first.contains("503") && headers.contains("Retry-After: 1"),
        "{first}"
    );
    assert!(
        get(&fx, "/wfpp/busy/item/9?fail=1&k=unit")
            .0
            .contains("200")
    );
    let times = get(&fx, "/wfpp/__times?prefix=/wfpp/busy/item/9").1;
    assert_eq!(times.matches(',').count(), 1, "two requests: {times}");
}
