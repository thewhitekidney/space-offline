//! Seeded, deterministic fuzzing of the stream framer, in the shape of
//! `eve-marshal/tests/fuzz.rs`: std only, a SplitMix64 PRNG, no crates.
//!
//! Every byte on the chat port is a stranger's until the login is done, so
//! for any bytes the framer
//!
//! 1. **never panics**;
//! 2. **gives the same events, and the same error, however the bytes are
//!    split into reads**;
//! 3. **holds at most [`Framer::LIMIT`] bytes** between reads, and builds
//!    elements no larger than what it was given;
//! 4. **does work in proportion to the input**, however small the reads are;
//! 5. **reads back** every generated well-formed stream as it was meant.
//!
//! A failure names its case; the seed is fixed, so it repeats.

use eve_xmpp::xml::MAX_ATTRS;
use eve_xmpp::{Element, Event, Framer, XmlError, escape};
use std::panic::{self, AssertUnwindSafe};
use std::time::{Duration, Instant};

const CASES: u64 = 20_000;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())]
    }
}

type Outcome = (Vec<Event>, Option<XmlError>);

/// Feed `input` in reads of the size `next` gives, taking every event after
/// each read, up to the end or the first error.
fn run(input: &[u8], mut next: impl FnMut() -> usize) -> Outcome {
    let mut f = Framer::new();
    let mut events = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let (now, later) = rest.split_at(next().clamp(1, rest.len()));
        rest = later;
        f.feed(now);
        loop {
            match f.next_event() {
                Ok(Some(e)) => events.push(e),
                Ok(None) => break,
                Err(e) => return (events, Some(e)),
            }
        }
        assert!(f.buffered() <= Framer::LIMIT, "holds {}", f.buffered());
    }
    (events, None)
}

/// Elements and heap bytes in `e`.
fn size(e: &Element) -> (usize, usize) {
    let own = e.name.len() + e.text.len();
    let attrs: usize = e.attrs.iter().map(|(k, v)| k.len() + v.len()).sum();
    e.children
        .iter()
        .map(size)
        .fold((1, own + attrs), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// The properties of `input`; its outcome.
fn check(case: u64, input: &[u8], r: &mut Rng) -> Outcome {
    let shown = || String::from_utf8_lossy(&input[..input.len().min(600)]).into_owned();
    let go = |next: &mut dyn FnMut() -> usize| {
        panic::catch_unwind(AssertUnwindSafe(|| run(input, next)))
            .unwrap_or_else(|_| panic!("case {case} panics on {}", shown()))
    };
    let whole = go(&mut || usize::MAX);
    let bytewise = go(&mut || 1);
    assert!(whole == bytewise, "case {case}, bytewise: {}", shown());
    let split = go(&mut || 1 + r.below(40));
    assert!(whole == split, "case {case}, split: {}", shown());
    let (mut nodes, mut heap) = (0, 0);
    for e in &whole.0 {
        if let Event::Open(e) | Event::Stanza(e) = e {
            let (n, h) = size(e);
            nodes += n;
            heap += h;
        }
    }
    assert!(nodes <= input.len() && heap <= input.len(), "case {case}");
    whole
}

const NAMES: &[&str] = &[
    "a",
    "iq",
    "x",
    "body",
    "xml:lang",
    "stream:features",
    "b-1.c",
];
const TEXTS: &[&str] = &["", "o7", "a <b> & 'c' \"d\"", "\u{e9}\u{2603}", "/>", "]]>"];

/// A random element, and its XML the way a peer might write it: either quote,
/// a raw `>` where that is legal, spaces inside tags.
fn element(r: &mut Rng, depth: usize, out: &mut String) -> Element {
    let mut e = Element::new(r.pick(NAMES));
    out.push('<');
    out.push_str(&e.name);
    for i in 0..r.below(4) {
        let (k, v) = (format!("k{i}"), (r.pick(TEXTS)).to_owned());
        let raw = escape(&v);
        let raw = if r.below(2) == 0 {
            raw.replace("&gt;", ">")
        } else {
            raw
        };
        let q = r.pick(&['\'', '"']);
        let gap = r.pick(&[" ", "\n ", "\t"]);
        let eq = r.pick(&["=", " = "]);
        out.push_str(&format!("{gap}{k}{eq}{q}{raw}{q}"));
        e.attrs.push((k, v));
    }
    out.push_str(r.pick(&["", " "]));
    if r.below(3) == 0 {
        out.push_str("/>");
        return e;
    }
    out.push('>');
    for _ in 0..r.below(3) {
        let t = r.pick(TEXTS);
        out.push_str(&escape(t));
        e.text.push_str(t);
        if depth < 6 {
            e.children.push(element(r, depth + 1, out));
        }
    }
    out.push_str(&format!("</{}{}>", e.name, r.pick(&["", " "])));
    e
}

/// A well-formed stream, and the stanzas in it.
fn stream(r: &mut Rng) -> (String, Vec<Element>) {
    let mut out = String::from(r.pick(&["", "<?xml version='1.0'?>", "<?xml version=\"1.0\"?>\n"]));
    out.push_str("<stream:stream to='eveoffline' version='1.0'>");
    let stanzas = (0..r.below(5))
        .map(|_| {
            out.push_str(r.pick(&["", "", " \r\n"]));
            element(r, 1, &mut out)
        })
        .collect();
    (out, stanzas)
}

#[test]
fn generated_streams_read_back_as_they_were_meant() {
    for case in 0..CASES / 4 {
        let mut r = Rng(0x786d_7070 ^ case << 24);
        let (mut xml, want) = stream(&mut r);
        xml.push_str("</stream:stream>");
        let (events, err) = check(case, xml.as_bytes(), &mut r);
        assert_eq!(err, None, "case {case}: {xml}");
        let got: Vec<Element> = events
            .iter()
            .filter_map(|e| match e {
                Event::Stanza(e) => Some(e.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(got, want, "case {case}: {xml}");
        assert!(matches!(events.first(), Some(Event::Open(_))));
        assert_eq!(events.last(), Some(&Event::Close));
    }
}

/// A well-formed stream with a few bytes changed, dropped, doubled or cut.
#[test]
fn damaged_streams_keep_the_properties() {
    let mut errors = 0;
    for case in 0..CASES / 2 {
        let mut r = Rng(0x6461_6d67 ^ case << 24);
        let mut b = stream(&mut r).0.into_bytes();
        for _ in 0..1 + r.below(4) {
            if b.is_empty() {
                break;
            }
            let at = r.below(b.len());
            match r.below(5) {
                0 => b[at] = r.next_u64() as u8,
                1 => b[at] = r.pick(b"<>/'\"=&;!?- "),
                2 => {
                    b.remove(at);
                }
                3 => {
                    let end = (at + 1 + r.below(20)).min(b.len());
                    let piece = b[at..end].to_vec();
                    b.splice(at..at, piece);
                }
                _ => b.truncate(at.max(1)),
            }
        }
        errors += usize::from(check(case, &b, &mut r).1.is_some());
    }
    assert!(errors > 1000, "only {errors} refused");
}

/// Markup thrown together from the pieces the scan and the parser care about.
#[test]
fn markup_soup_keeps_the_properties() {
    const PIECES: &[&str] = &[
        "<",
        ">",
        "/",
        "</",
        "/>",
        "<a",
        "<a>",
        "</a>",
        "<a/>",
        "'",
        "\"",
        "=",
        " k='",
        " k=\"",
        "<!",
        "<!--",
        "<![CDATA[",
        "<?",
        "<?xml ",
        "?>",
        "&",
        "&lt;",
        "&#9;",
        ";",
        " ",
        "\n",
        "x",
        "-",
        "\u{e9}",
        "</stream:stream>",
    ];
    for case in 0..CASES {
        let mut r = Rng(0x736f_7570 ^ case << 24);
        let mut s = String::from(r.pick(&["", "<stream:stream>", "<stream:stream><a>"]));
        for _ in 0..r.below(25) {
            s.push_str(r.pick(PIECES));
        }
        check(case, s.as_bytes(), &mut r);
    }
}

/// Large items of each kind, over and under the limit, in reads of one byte:
/// each is refused or read in time that grows with its length only.
#[test]
fn large_items_are_bounded_in_time_and_memory() {
    let fill = |head: &str, unit: &str, tail: &str, n: usize| {
        let mut s = String::from("<stream:stream>");
        s.push_str(head);
        while s.len() < n {
            s.push_str(unit);
        }
        s + tail
    };
    let near = Framer::LIMIT - 64;
    let past = Framer::LIMIT * 3;
    let mut r = Rng(7);
    let started = Instant::now();
    for (case, (head, unit, tail)) in [
        ("<a>", "<b/>", "</a>"),
        ("<a>", "<b>x</b>", "</a>"),
        ("<a>", ">", "</a>"),
        ("<a>", "&amp;", "</a>"),
        ("<a k='", ">", "'/>"),
        ("<a ", " ", "/>"),
        ("<a", "a", "/>"),
    ]
    .into_iter()
    .enumerate()
    {
        let case = case as u64;
        let (events, err) = check(case, fill(head, unit, tail, near).as_bytes(), &mut r);
        assert_eq!((events.len(), err), (2, None), "{head}{unit}");
        let (events, err) = check(case, fill(head, unit, tail, past).as_bytes(), &mut r);
        assert_eq!((events.len(), err), (1, Some(XmlError::TooLarge)), "{head}");
    }
    // Many attributes are refused by their number, deep nesting by its depth.
    let mut many = String::from("<stream:stream><a");
    for i in 0..MAX_ATTRS * 100 {
        many.push_str(&format!(" k{i}=''"));
    }
    many.push_str("/>");
    let deep = fill("", "<a>", "", near);
    for (case, s) in [many, deep].iter().enumerate() {
        let (_, err) = check(case as u64, s.as_bytes(), &mut r);
        assert!(matches!(err, Some(XmlError::Malformed(_))), "{err:?}");
    }
    // Under a second in a debug build.
    assert!(started.elapsed() < Duration::from_secs(20));
}
