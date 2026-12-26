//! Turns HTML mail into plain blocks of text.
//!
//! There is no browser engine here: no scripts, no styles, no forms and no
//! network access. Pictures are counted, never loaded.

use crate::util::hidden;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Text,
    Heading,
    Item,
    Quote,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub link: Option<usize>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Block {
    pub kind: Kind,
    pub spans: Vec<Span>,
    /// Name of a picture that came with the message.
    pub pic: Option<String>,
    /// The next line of the same paragraph.
    pub tight: bool,
}

impl Block {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    pub href: String,
    pub text: String,
}

#[derive(Default, Debug, Clone)]
pub struct Doc {
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    /// Pictures that would have been loaded from the internet.
    pub images: usize,
    /// Invisible pictures whose only purpose is to report the reading.
    pub trackers: usize,
}

const MAX_TEXT: usize = 400_000;
const MAX_LINKS: usize = 2_000;

#[derive(Clone, Copy, Default)]
struct Style {
    hidden: bool,
    bold: bool,
    italic: bool,
    heading: bool,
    item: bool,
    quote: bool,
    pre: bool,
    link: Option<usize>,
}

#[derive(Default)]
struct Build {
    doc: Doc,
    now: Block,
    /// A new paragraph begins, not only a new line.
    gap: bool,
    open: Vec<(String, Style)>,
    len: usize,
}

struct Sink(RefCell<Build>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut b = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => return b.tag(&tag),
            Token::CharacterTokens(s) => b.text(&s),
            Token::EOFToken => b.flush(),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn attr<'a>(t: &'a Tag, name: &str) -> Option<&'a str> {
    t.attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value)
}

fn invisible(t: &Tag) -> bool {
    if attr(t, "hidden").is_some() {
        return true;
    }
    let s: String = attr(t, "style").unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    s.split(';').any(|p| match p.split_once(':') {
        Some(("display", v)) => v.starts_with("none"),
        Some(("visibility", v)) => v.starts_with("hidden"),
        Some(("mso-hide", v)) => v.starts_with("all"),
        Some(("opacity" | "font-size" | "max-height", v)) => v.trim_end_matches("!important").trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%').parse::<f32>().is_ok_and(|n| n < 0.02),
        _ => false,
    })
}

fn tiny(t: &Tag) -> bool {
    let small = |n: &str| attr(t, n).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok()).is_some_and(|v| v <= 2.0);
    let style: String = attr(t, "style").unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    let css = |n: &str| style.split(';').any(|p| p.split_once(':').is_some_and(|(k, v)| k == n && v.trim_end_matches("!important").trim_end_matches("px").parse::<f32>().is_ok_and(|v| v <= 2.0)));
    (small("width") && small("height")) || (css("width") && css("height"))
}

impl Build {
    fn style(&self) -> Style {
        self.open.last().map(|o| o.1).unwrap_or_default()
    }

    fn flush(&mut self) {
        let mut b = std::mem::take(&mut self.now);
        if let Some(l) = b.spans.last_mut() {
            l.text.truncate(l.text.trim_end().len());
        }
        b.spans.retain(|s| !s.text.is_empty());
        if b.spans.iter().any(|s| !s.text.trim().is_empty()) {
            b.tight = !std::mem::take(&mut self.gap) && self.doc.blocks.last().is_some_and(|l| l.pic.is_none() && l.kind == b.kind);
            self.doc.blocks.push(b);
        }
    }

    fn text(&mut self, s: &str) {
        let st = self.style();
        if st.hidden || self.len > MAX_TEXT {
            return;
        }
        if st.pre {
            for (i, l) in s.split('\n').enumerate() {
                if i > 0 {
                    self.flush();
                }
                self.push(l, st);
            }
        } else {
            self.push(s, st);
        }
    }

    fn push(&mut self, s: &str, st: Style) {
        if self.now.spans.is_empty() {
            self.now.kind = if st.heading {
                Kind::Heading
            } else if st.quote {
                Kind::Quote
            } else if st.item {
                Kind::Item
            } else {
                Kind::Text
            };
        }
        let mut space = self.now.spans.last().is_none_or(|l| l.text.ends_with(' '));
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if c.is_whitespace() {
                if !space {
                    out.push(' ');
                }
                space = true;
            } else if !hidden(c) {
                out.push(c);
                space = false;
            }
        }
        if out.is_empty() {
            return;
        }
        self.len += out.len();
        if let Some(l) = st.link.and_then(|i| self.doc.links.get_mut(i)) {
            if l.text.len() < 500 {
                l.text.push_str(&out);
            }
        }
        match self.now.spans.last_mut() {
            Some(l) if (l.bold, l.italic, l.link) == (st.bold, st.italic, st.link) => l.text.push_str(&out),
            _ => self.now.spans.push(Span { text: out, bold: st.bold, italic: st.italic, link: st.link }),
        }
    }

    fn tag(&mut self, t: &Tag) -> TokenSinkResult<()> {
        let name = &*t.name;
        let block = matches!(name, "p" | "div" | "tr" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "ul" | "ol" | "blockquote" | "pre" | "hr" | "br" | "section" | "article" | "header" | "footer" | "center" | "address" | "dt" | "dd" | "form" | "fieldset" | "body");
        if block {
            // An empty line or a paragraph makes a gap, others only a new line.
            let empty = name == "br" && self.now.spans.iter().all(|s| s.text.trim().is_empty());
            self.flush();
            self.gap |= empty || !matches!(name, "div" | "br" | "address" | "tr" | "li" | "body" | "center");
        }
        if t.kind == TagKind::EndTag {
            if name == "td" || name == "th" {
                self.push(" ", self.style());
            }
            if let Some(i) = self.open.iter().rposition(|o| o.0 == name) {
                self.open.truncate(i);
            }
            return TokenSinkResult::Continue;
        }
        // These elements end when the next one of the same kind starts.
        if matches!(name, "p" | "li" | "td" | "th" | "tr" | "dt" | "dd" | "a") && self.open.last().is_some_and(|o| o.0 == name) {
            self.open.pop();
        }
        let mut st = self.style();
        match name {
            // Their content is never text for the reader.
            "script" | "style" | "noscript" | "iframe" | "noembed" | "noframes" | "xmp" => {
                self.enter(name, Style { hidden: true, ..st });
                return TokenSinkResult::RawData(if name == "script" { RawKind::ScriptData } else { RawKind::Rawtext });
            }
            "title" | "textarea" => {
                self.enter(name, Style { hidden: true, ..st });
                return TokenSinkResult::RawData(RawKind::Rcdata);
            }
            "img" | "image" => {
                let src = attr(t, "src").unwrap_or_default().trim().to_ascii_lowercase();
                if src.starts_with("http:") || src.starts_with("https:") || src.starts_with("//") {
                    if tiny(t) || invisible(t) || st.hidden {
                        self.doc.trackers += 1;
                    } else {
                        self.doc.images += 1;
                    }
                }
                let own = attr(t, "src").map(str::trim).filter(|s| s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("cid:")));
                if let Some(s) = own.filter(|_| !invisible(t) && !st.hidden && !tiny(t) && self.doc.blocks.len() < 5_000) {
                    self.flush();
                    self.doc.blocks.push(Block { pic: Some(s[4..].chars().take(300).collect()), ..Default::default() });
                    return TokenSinkResult::Continue;
                }
                let alt = attr(t, "alt").unwrap_or_default().to_owned();
                if !invisible(t) && !st.hidden && alt.chars().count() <= 200 {
                    self.push(&alt, st);
                }
                return TokenSinkResult::Continue;
            }
            "br" | "hr" | "meta" | "link" | "base" | "input" | "col" | "wbr" | "area" | "source" | "embed" | "param" | "track" => return TokenSinkResult::Continue,
            "b" | "strong" | "th" => st.bold = true,
            "i" | "em" => st.italic = true,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => st.heading = true,
            "li" => st.item = true,
            "blockquote" => st.quote = true,
            "pre" => st.pre = true,
            "a" => {
                st.link = None;
                if let Some(h) = attr(t, "href").filter(|_| self.doc.links.len() < MAX_LINKS) {
                    let h = h.trim();
                    if !h.is_empty() && !h.starts_with('#') {
                        self.doc.links.push(Link { href: h.chars().take(8_000).collect(), text: String::new() });
                        st.link = Some(self.doc.links.len() - 1);
                    }
                }
            }
            _ => {}
        }
        st.hidden |= invisible(t);
        self.enter(name, st);
        TokenSinkResult::Continue
    }

    fn enter(&mut self, name: &str, st: Style) {
        if self.open.len() < 2_000 {
            self.open.push((name.to_owned(), st));
        }
    }
}

pub fn read(html: &str) -> Doc {
    let q = BufferQueue::default();
    // Longer mails are cut. The limit keeps the program responsive.
    let mut end = html.len().min(4_000_000);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    q.push_back(StrTendril::from(&html[..end]));
    let t = Tokenizer::new(Sink(RefCell::new(Build::default())), Default::default());
    let _ = t.feed(&q);
    t.end();
    let mut b = t.sink.0.take();
    b.flush();
    b.doc
}

/// Plain text mail. Web addresses become links.
pub fn plain(text: &str) -> Doc {
    let mut d = Doc::default();
    let mut para = Block::default();
    let mut used = 0;
    for line in text.lines() {
        used += line.len();
        if used > MAX_TEXT {
            break;
        }
        let quoted = line.starts_with('>');
        let l: String = line.trim_start_matches(['>', ' ']).chars().filter(|c| *c == '\t' || !hidden(*c)).collect();
        if l.trim().is_empty() {
            if !para.spans.is_empty() {
                d.blocks.push(std::mem::take(&mut para));
            }
            continue;
        }
        let kind = if quoted { Kind::Quote } else { Kind::Text };
        if !para.spans.is_empty() && para.kind != kind {
            d.blocks.push(std::mem::take(&mut para));
        }
        para.kind = kind;
        if let Some(s) = para.spans.last_mut() {
            s.text.push('\n');
        }
        let mut rest = l.trim_end();
        while let Some(at) = web(rest) {
            let end = rest[at..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).map(|e| at + e).unwrap_or(rest.len());
            let url = rest[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'']);
            let stop = at + url.len();
            para.spans.push(Span { text: rest[..at].into(), ..Default::default() });
            let link = (d.links.len() < MAX_LINKS).then(|| {
                d.links.push(Link { href: url.into(), text: url.into() });
                d.links.len() - 1
            });
            para.spans.push(Span { text: url.into(), link, ..Default::default() });
            rest = &rest[stop..];
        }
        para.spans.push(Span { text: rest.into(), ..Default::default() });
    }
    if !para.spans.is_empty() {
        d.blocks.push(para);
    }
    d
}

pub(crate) fn web(s: &str) -> Option<usize> {
    // Both schemes are ASCII, so searching bytes keeps character boundaries.
    let b = s.as_bytes();
    (0..b.len().saturating_sub(8)).find(|&i| b[i..].len() > 8 && (b[i..i + 8].eq_ignore_ascii_case(b"https://") || b[i..i + 7].eq_ignore_ascii_case(b"http://")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(h: &str) -> Vec<String> {
        read(h).blocks.iter().map(Block::text).collect()
    }

    #[test]
    fn readable_text() {
        assert_eq!(texts("<p>Hello <b>you</b></p><ul><li>one<li>two</ul>"), ["Hello you", "one", "two"]);
        assert_eq!(texts("<table><tr><td>Sum</td><td>5&nbsp;&euro;</td></tr></table>"), ["Sum 5 €"]);
        assert_eq!(texts("<pre>a\nb</pre>"), ["a", "b"]);
    }

    #[test]
    fn nothing_active_survives() {
        let h = "<title>x</title><style>p{}</style><script>alert('</p>')</script><p onclick=evil()>ok</p><iframe src=x>no</iframe><div style='display:none'>secret<div>deep</div></div>end";
        assert_eq!(texts(h), ["ok", "end"]);
        assert_eq!(texts("<span style='font-size:0px'>x</span>y<p hidden>z</p>"), ["y"]);
    }

    #[test]
    fn pictures_are_counted() {
        let d = read("<img src=https://a.b/x.png width=300><img src='https://t.b/o.gif' width=1 height=1><img src=cid:1><img src='//c.d/p' style='display:none'>");
        assert_eq!((d.images, d.trackers), (1, 2));
    }

    #[test]
    fn links_keep_their_visible_text() {
        let d = read("<a href='https://evil.invalid/x'>www.<b>bank</b>.example</a>");
        assert_eq!(d.links, [Link { href: "https://evil.invalid/x".into(), text: "www.bank.example".into() }]);
        let p = plain("See https://example.com/a?b=1.\n> old\n\nBye");
        assert_eq!(p.links[0].href, "https://example.com/a?b=1");
        assert_eq!(p.blocks.len(), 3);
        plain("ä https://ü");
    }

    #[test]
    fn deep_nesting_is_harmless() {
        assert_eq!(texts(&("<div><b>".repeat(100_000) + "end")), ["end"]);
    }
}
