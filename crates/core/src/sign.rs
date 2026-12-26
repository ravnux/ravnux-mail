//! Designed signatures: a small rich text, its HTML form and what is sent.
//!
//! Whatever is typed as HTML goes through a list of allowed tags and
//! attributes. Scripts, forms and anything loaded from the internet are left
//! out, and every open tag is closed again.

use crate::compose::Attached;
use crate::html::web;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;

/// Stands for a picture in the text.
pub const PIC: char = '\u{fffc}';

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Sign {
    pub id: String,
    pub name: String,
    pub html: String,
    /// Written as HTML, so it is opened that way again.
    pub raw: bool,
    pub pics: Vec<Attached>,
    /// Go along with every message.
    pub files: Vec<Attached>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub mono: bool,
    /// 0 normal, 1 small, 2 large, 3 very large.
    pub size: u8,
    pub color: Option<[u8; 3]>,
    /// Number of the link and of the picture, counted from one.
    pub link: u16,
    pub pic: u16,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Para {
    /// 0 left, 1 middle, 2 right.
    pub align: u8,
    /// 1 dots, 2 numbers.
    pub list: u8,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Rich {
    pub text: String,
    /// One for each character.
    pub look: Vec<Look>,
    /// One for each line.
    pub para: Vec<Para>,
    pub links: Vec<String>,
    /// Name and width of each picture.
    pub pics: Vec<(String, u32)>,
    /// How the next typed character looks.
    pub next: Option<Look>,
}

impl Default for Rich {
    fn default() -> Self {
        Rich { text: String::new(), look: Vec::new(), para: vec![Para::default()], links: Vec::new(), pics: Vec::new(), next: None }
    }
}

/// The look of a letter as it is stored beside its text: how many characters
/// or lines in a row look the same.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Design {
    pub look: Vec<(u32, Look)>,
    pub para: Vec<(u32, Para)>,
    pub links: Vec<String>,
    pub pics: Vec<(String, u32)>,
}

fn runs<T: Copy + PartialEq>(l: &[T]) -> Vec<(u32, T)> {
    let mut out: Vec<(u32, T)> = Vec::new();
    for x in l {
        match out.last_mut() {
            Some(o) if o.1 == *x => o.0 += 1,
            _ => out.push((1, *x)),
        }
    }
    out
}

/// Spreads runs to exactly `n` values, whatever a file may say.
fn spread<T: Copy + Default>(l: &[(u32, T)], n: usize) -> Vec<T> {
    l.iter().flat_map(|(k, x)| std::iter::repeat_n(*x, *k as usize)).chain(std::iter::repeat(T::default())).take(n).collect()
}

pub const SIZES: [u32; 4] = [15, 12, 19, 26];

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Addresses that may stand behind a link.
pub fn link(s: &str) -> Option<String> {
    let s = s.trim();
    let u = url::Url::parse(s).ok()?;
    match u.scheme() {
        "http" | "https" if u.host_str().is_some() => Some(u.to_string()),
        "mailto" | "tel" => Some(s.chars().filter(|c| c.is_ascii_graphic()).collect()),
        _ => None,
    }
}

/// Completes what people type: `www.x.de`, `me@x.de` or a phone number.
pub fn guess(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some(l) = link(s) {
        return Some(l);
    }
    let digits = s.chars().filter(char::is_ascii_digit).count();
    if s.contains('@') && !s.contains([' ', '/', ':']) {
        return link(&format!("mailto:{s}"));
    }
    if digits > 4 && s.chars().all(|c| c.is_ascii_digit() || " +-/()".contains(c)) {
        return link(&format!("tel:{}", s.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect::<String>()));
    }
    if s.contains('.') && !s.contains([' ', ':']) {
        return link(&format!("https://{s}"));
    }
    None
}

impl Rich {
    pub fn plain(text: &str) -> Rich {
        let mut r = Rich::default();
        r.sync(text);
        r
    }

    /// Nothing for a letter without any design.
    pub fn design(&self) -> Option<Design> {
        (!self.is_plain()).then(|| Design { look: runs(&self.look), para: runs(&self.para), links: self.links.clone(), pics: self.pics.clone() })
    }

    pub fn with(text: &str, d: Option<&Design>) -> Rich {
        let mut r = Rich::plain(text);
        if let Some(d) = d {
            r.look = spread(&d.look, r.look.len());
            r.para = spread(&d.para, r.para.len());
            (r.links, r.pics) = (d.links.clone(), d.pics.clone());
        }
        r
    }

    /// Without characters that have no place in a message.
    fn calm(&self) -> Rich {
        let keep = |c: &char| matches!(c, '\n' | '\t') || !c.is_control();
        let mut r = self.clone();
        r.text.retain(|c| keep(&c));
        r.look = self.text.chars().zip(&self.look).filter(|x| keep(&x.0)).map(|x| *x.1).collect();
        r
    }

    /// Some lines of it, without the first `cut` characters of each.
    fn part(&self, from: usize, to: usize, cut: impl Fn(&str) -> usize) -> Rich {
        let mut r = Rich { para: Vec::new(), links: self.links.clone(), pics: self.pics.clone(), ..Default::default() };
        let mut i = 0;
        for (n, l) in self.text.split('\n').enumerate() {
            let len = l.chars().count();
            if (from..to).contains(&n) {
                if n > from {
                    r.text.push('\n');
                    r.look.push(Look::default());
                }
                let k = cut(l).min(len);
                r.text.extend(l.chars().skip(k));
                r.look.extend_from_slice(&self.look[i + k..i + len]);
                r.para.push(self.para.get(n).copied().unwrap_or_default());
            }
            i += len + 1;
        }
        if r.para.is_empty() {
            r.para.push(Para::default());
        }
        r
    }

    /// Addresses in the text become links.
    fn find_links(&mut self) {
        let mut found = Vec::new();
        let mut i = 0;
        for l in self.text.split('\n') {
            let mut at = 0;
            while let Some(w) = l[at..].split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).next() {
                let next = at + w.len() + l[at + w.len()..].chars().next().map_or(1, char::len_utf8);
                if let Some(b) = web(w).or_else(|| w.find("www.").filter(|b| !w[..*b].ends_with(char::is_alphanumeric))) {
                    let u = w[b..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'']);
                    found.extend(guess(u).map(|x| (i + l[..at + b].chars().count(), u.chars().count(), x)));
                }
                if next > l.len() {
                    break;
                }
                at = next;
            }
            i += l.chars().count() + 1;
        }
        for (a, n, u) in found {
            if self.links.len() < 1_000 && self.look[a..a + n].iter().all(|l| l.link == 0) {
                self.links.push(u);
                let n2 = self.links.len() as u16;
                self.look[a..a + n].iter_mut().for_each(|l| l.link = n2);
            }
        }
    }

    /// HTML in which quoted lines are set off.
    fn flow(&self, depth: u8) -> String {
        let quoted: Vec<bool> = self.text.split('\n').map(|l| depth < 20 && l.starts_with('>')).collect();
        let (mut out, mut a) = (String::new(), 0);
        while a < quoted.len() {
            let b = a + quoted[a..].iter().take_while(|q| **q == quoted[a]).count();
            if quoted[a] {
                let inner = self.part(a, b, |l| if l.starts_with("> ") { 2 } else { 1 });
                out += &format!("<blockquote style=\"margin:0 0 0 6px;padding:0 0 0 10px;border-left:2px solid #999999\">{}</blockquote>\n", inner.flow(depth + 1));
            } else {
                let mut p = self.part(a, b, |_| 0);
                p.find_links();
                out += &p.html();
            }
            a = b;
        }
        out
    }

    /// Takes over a changed text. New characters look like their neighbours.
    pub fn sync(&mut self, new: &str) {
        if self.text == new {
            return;
        }
        let (a, b): (Vec<char>, Vec<char>) = (self.text.chars().collect(), new.chars().collect());
        let p = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let most = a.len().min(b.len()) - p;
        let q = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
        let look = self.next.unwrap_or_else(|| Look { pic: 0, ..p.checked_sub(1).and_then(|i| self.look.get(i)).copied().unwrap_or_default() });
        self.look.splice(p..a.len() - q, std::iter::repeat_n(look, b.len() - q - p));
        let lines = |c: &[char]| c.iter().filter(|c| **c == '\n').count();
        let (l, gone, more) = (lines(&a[..p]), lines(&a[p..a.len() - q]), lines(&b[p..b.len() - q]));
        let like = self.para.get(l).copied().unwrap_or_default();
        self.para.splice(l + 1..l + 1 + gone, std::iter::repeat_n(like, more));
        self.text = new.to_owned();
    }

    /// Puts text in the place of a range of characters.
    pub fn put(&mut self, from: usize, to: usize, s: &str) {
        let c: Vec<char> = self.text.chars().collect();
        let (from, to) = (from.min(c.len()), to.min(c.len()));
        let n: String = c[..from].iter().copied().chain(s.chars()).chain(c[to..].iter().copied()).collect();
        // Said directly, because equal letters nearby would mislead `sync`.
        let look = self.next.unwrap_or_else(|| Look { pic: 0, ..from.checked_sub(1).and_then(|i| self.look.get(i)).copied().unwrap_or_default() });
        self.look.splice(from..to, std::iter::repeat_n(look, s.chars().count()));
        let l = c[..from].iter().filter(|c| **c == '\n').count();
        let gone = c[from..to].iter().filter(|c| **c == '\n').count();
        let like = self.para.get(l).copied().unwrap_or_default();
        self.para.splice(l + 1..l + 1 + gone, std::iter::repeat_n(like, s.matches('\n').count()));
        self.text = n;
    }

    /// Puts a picture on a line of its own. Returns the place behind it.
    pub fn picture(&mut self, at: usize, id: &str, width: u32) -> usize {
        let c: Vec<char> = self.text.chars().collect();
        let at = at.min(c.len());
        let before = at > 0 && c[at - 1] != '\n';
        let s = format!("{}{PIC}\n", if before { "\n" } else { "" });
        self.put(at, at, &s);
        self.pics.push((id.to_owned(), width));
        let i = at + usize::from(before);
        self.look[i] = Look { pic: self.pics.len() as u16, ..Default::default() };
        i + 2
    }

    pub fn style(&mut self, from: usize, to: usize, f: impl Fn(&mut Look)) {
        if from == to {
            let mut l = self.next.unwrap_or_else(|| Look { pic: 0, ..self.at(from) });
            f(&mut l);
            self.next = Some(l);
            return;
        }
        for l in self.look.iter_mut().take(to).skip(from) {
            let pic = l.pic;
            f(l);
            l.pic = pic;
        }
    }

    /// The look at a place of the cursor.
    pub fn at(&self, i: usize) -> Look {
        self.next.unwrap_or_else(|| self.look.get(i.saturating_sub(1)).or(self.look.first()).copied().unwrap_or_default())
    }

    /// First and last line of a range.
    pub fn lines(&self, from: usize, to: usize) -> std::ops::RangeInclusive<usize> {
        let n = |k: usize| self.text.chars().take(k).filter(|c| *c == '\n').count();
        n(from)..=n(to)
    }

    pub fn is_plain(&self) -> bool {
        self.look.iter().all(|l| *l == Look::default()) && self.para.iter().all(|p| *p == Para::default())
    }

    /// For readers that only show text.
    pub fn words(&self) -> String {
        let mut out = String::new();
        let (mut number, chars) = (0, self.text.chars().collect::<Vec<_>>());
        let mut i = 0;
        for (n, l) in self.text.split('\n').enumerate() {
            match self.para.get(n).map(|p| p.list) {
                Some(1) => out.push_str("• "),
                Some(2) => {
                    number += 1;
                    out.push_str(&format!("{number}. "));
                }
                _ => number = 0,
            }
            for k in i..i + l.chars().count() {
                if chars[k] != PIC {
                    out.push(chars[k]);
                }
                // The target of a link follows, if the text does not show it.
                let here = self.look[k].link;
                if here > 0 && self.look.get(k + 1).filter(|_| k + 1 < i + l.chars().count()).is_none_or(|x| x.link != here) {
                    let u = self.links.get(here as usize - 1).cloned().unwrap_or_default();
                    let bare = u.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("mailto:").trim_end_matches('/');
                    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
                    if !out.contains(bare) && !(u.starts_with("tel:") && digits(&out).contains(&digits(&u))) {
                        out.push_str(&format!(" ({})", u.trim_start_matches("mailto:").trim_start_matches("tel:")));
                    }
                }
            }
            i += l.chars().count() + 1;
            out.push('\n');
        }
        while out.contains("\n\n\n") {
            out = out.replace("\n\n\n", "\n\n");
        }
        out.trim_matches('\n').trim_end().to_owned()
    }

    pub fn html(&self) -> String {
        let chars: Vec<char> = self.text.chars().collect();
        let mut out = String::new();
        let (mut i, mut open) = (0, 0u8);
        let lines: Vec<usize> = self.text.split('\n').map(|l| l.chars().count()).collect();
        for (n, len) in lines.iter().enumerate() {
            let p = self.para.get(n).copied().unwrap_or_default();
            let tag = |l| if l == 1 { "ul" } else { "ol" };
            if open != p.list {
                if open > 0 {
                    out += &format!("</{}>\n", tag(open));
                }
                if p.list > 0 {
                    out += &format!("<{}>\n", tag(p.list));
                }
                open = p.list;
            }
            let el = if p.list > 0 { "li" } else { "div" };
            let align = ["", " style=\"text-align:center\"", " style=\"text-align:right\""][p.align.min(2) as usize];
            out += &format!("<{el}{align}>");
            if *len == 0 {
                out += "<br>";
            }
            let mut k = i;
            while k < i + len {
                let l = self.look[k];
                let mut e = k + 1;
                while e < i + len && self.look[e] == l && l.pic == 0 {
                    e += 1;
                }
                self.run(&chars[k..e], l, &mut out);
                k = e;
            }
            out += &format!("</{el}>\n");
            i += len + 1;
        }
        if open > 0 {
            out += if open == 1 { "</ul>\n" } else { "</ol>\n" };
        }
        out
    }

    fn run(&self, c: &[char], l: Look, out: &mut String) {
        let mut close = Vec::new();
        let mut tag = |a: String, b: &'static str, out: &mut String| {
            *out += &a;
            close.push(b);
        };
        if let Some(u) = (l.link as usize).checked_sub(1).and_then(|i| self.links.get(i)) {
            tag(format!("<a href=\"{}\">", escape(u)), "</a>", out);
        }
        if l.size > 0 || l.color.is_some() {
            let mut s = Vec::new();
            if l.size > 0 {
                s.push(format!("font-size:{}px", SIZES[l.size.min(3) as usize]));
            }
            if let Some([r, g, b]) = l.color {
                s.push(format!("color:#{r:02x}{g:02x}{b:02x}"));
            }
            tag(format!("<span style=\"{}\">", s.join(";")), "</span>", out);
        }
        for (on, a, b) in [(l.bold, "<b>", "</b>"), (l.italic, "<i>", "</i>"), (l.under, "<u>", "</u>"), (l.mono, "<code>", "</code>")] {
            if on {
                tag(a.into(), b, out);
            }
        }
        if let Some((id, w)) = (l.pic as usize).checked_sub(1).and_then(|i| self.pics.get(i)) {
            let w = if *w > 0 { format!(" width=\"{w}\"") } else { String::new() };
            *out += &format!("<img src=\"cid:{}\"{w} alt=\"\">", escape(id));
        } else {
            let s: String = c.iter().filter(|c| **c != PIC).collect();
            // Several spaces in a row would melt into one.
            *out += &escape(&s).replace("  ", " &nbsp;").replace("  ", " &nbsp;");
        }
        for b in close.iter().rev() {
            *out += b;
        }
    }
}

struct Sink<T>(RefCell<T>);

trait Eat {
    fn tag(&mut self, t: &Tag);
    fn text(&mut self, s: &str);
}

impl<T: Eat> TokenSink for Sink<T> {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut b = self.0.borrow_mut();
        match token {
            Token::TagToken(t) => {
                b.tag(&t);
                if t.kind == TagKind::StartTag {
                    match &*t.name {
                        "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
                        "style" | "noscript" | "iframe" | "xmp" | "noembed" | "noframes" => return TokenSinkResult::RawData(RawKind::Rawtext),
                        "title" | "textarea" => return TokenSinkResult::RawData(RawKind::Rcdata),
                        _ => {}
                    }
                }
            }
            Token::CharacterTokens(s) => b.text(&s),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn walk<T: Eat>(html: &str, to: T) -> T {
    let q = BufferQueue::default();
    let html: String = html.chars().take(200_000).collect();
    q.push_back(StrTendril::from(html.as_str()));
    let t = Tokenizer::new(Sink(RefCell::new(to)), Default::default());
    let _ = t.feed(&q);
    t.end();
    t.sink.0.into_inner()
}

fn attr<'a>(t: &'a Tag, name: &str) -> Option<&'a str> {
    t.attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value)
}

/// Only their closing tag ends the silence.
const SILENT: &[&str] = &["script", "style", "noscript", "iframe", "xmp", "noembed", "noframes", "title", "textarea", "object", "svg", "math", "template", "select"];
const TAGS: &[&str] = &["a", "b", "strong", "i", "em", "u", "s", "small", "big", "sub", "sup", "span", "font", "div", "p", "br", "hr", "ul", "ol", "li", "table", "tbody", "thead", "tfoot", "tr", "td", "th", "img", "code", "pre", "h1", "h2", "h3", "h4", "center", "blockquote", "address"];
const ATTRS: &[&str] = &["style", "width", "height", "align", "valign", "alt", "title", "color", "size", "face", "bgcolor", "border", "cellpadding", "cellspacing", "colspan", "rowspan", "dir"];
const STYLES: &[&str] = &["color", "background-color", "background", "font", "font-size", "font-weight", "font-style", "font-family", "line-height", "letter-spacing", "text-align", "text-decoration", "text-transform", "vertical-align", "white-space", "width", "height", "max-width", "min-width", "display", "margin", "margin-top", "margin-right", "margin-bottom", "margin-left", "padding", "padding-top", "padding-right", "padding-bottom", "padding-left", "border", "border-top", "border-right", "border-bottom", "border-left", "border-color", "border-width", "border-style", "border-radius", "border-collapse", "border-spacing"];

fn safe_style(s: &str) -> String {
    let mut out = Vec::new();
    for p in s.split(';') {
        let Some((k, v)) = p.split_once(':') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        // Without brackets for addresses, comments and escapes nothing can
        // be loaded from anywhere.
        let calm = v.chars().all(|c| c.is_alphanumeric() || " #.,%-'!()".contains(c));
        let low = v.to_ascii_lowercase();
        if STYLES.contains(&k.as_str()) && calm && !low.contains("url") && !low.contains("expression") && !low.contains("image") && v.len() < 200 {
            out.push(format!("{k}:{v}"));
        }
    }
    out.join(";")
}

struct Clean<'a> {
    out: String,
    open: Vec<String>,
    silent: Option<String>,
    pics: &'a dyn Fn(&str) -> Option<String>,
    left_out: bool,
}

impl Eat for Clean<'_> {
    fn text(&mut self, s: &str) {
        if self.silent.is_none() {
            self.out += &escape(s);
        }
    }

    fn tag(&mut self, t: &Tag) {
        let n = &*t.name;
        if let Some(s) = &self.silent {
            if t.kind == TagKind::EndTag && s == n {
                self.silent = None;
            }
            return;
        }
        if SILENT.contains(&n) {
            self.left_out = true;
            if t.kind == TagKind::StartTag && !t.self_closing {
                self.silent = Some(n.to_owned());
            }
            return;
        }
        if !TAGS.contains(&n) {
            self.left_out |= !matches!(n, "html" | "head" | "body" | "meta");
            return;
        }
        if t.kind == TagKind::EndTag {
            if let Some(i) = self.open.iter().rposition(|o| o == n) {
                for x in self.open.split_off(i).iter().rev() {
                    self.out += &format!("</{x}>");
                }
            }
            return;
        }
        let mut a = String::new();
        if n == "img" {
            let src = attr(t, "src").unwrap_or_default().trim();
            let Some(id) = src.strip_prefix("cid:").and_then(|i| (self.pics)(i)) else {
                self.left_out = true;
                return;
            };
            a += &format!(" src=\"cid:{}\"", escape(&id));
        }
        for x in &t.attrs {
            let k = &*x.name.local;
            let v: &str = &x.value;
            if k == "href" && n == "a" {
                match guess(v) {
                    Some(u) => a += &format!(" href=\"{}\"", escape(&u)),
                    None => self.left_out = true,
                }
            } else if k == "style" {
                let s = safe_style(v);
                self.left_out |= s.split(';').count() < v.split(';').filter(|p| !p.trim().is_empty()).count();
                if !s.is_empty() {
                    a += &format!(" style=\"{}\"", escape(&s));
                }
            } else if ATTRS.contains(&k) && v.len() < 200 {
                a += &format!(" {k}=\"{}\"", escape(v));
            } else if k != "src" {
                self.left_out |= k.starts_with("on") || k == "background";
            }
        }
        self.out += &format!("<{n}{a}>");
        if !matches!(n, "br" | "hr" | "img") && self.open.len() < 200 {
            self.open.push(n.to_owned());
        }
    }
}

/// HTML that may be sent, and whether something had to be left out. `pics`
/// gives a known picture its name in the message.
pub fn clean(html: &str, pics: &dyn Fn(&str) -> Option<String>) -> (String, bool) {
    let mut c = walk(html, Clean { out: String::new(), open: Vec::new(), silent: None, pics, left_out: false });
    for x in c.open.iter().rev() {
        c.out += &format!("</{x}>");
    }
    (c.out, c.left_out)
}

#[derive(Default)]
struct Read {
    r: Rich,
    open: Vec<(String, Look, Para)>,
    silent: Option<String>,
    /// The line has begun.
    begun: bool,
    space: bool,
    simple: bool,
}

impl Read {
    fn now(&self) -> (Look, Para) {
        self.open.last().map(|o| (o.1, o.2)).unwrap_or_default()
    }

    fn line(&mut self) {
        if self.begun {
            self.push('\n', Look::default());
            self.r.para.push(self.now().1);
            self.begun = false;
        }
        self.space = true;
    }

    fn push(&mut self, c: char, l: Look) {
        self.r.text.push(c);
        self.r.look.push(l);
    }

    fn begin(&mut self) {
        if !self.begun {
            self.begun = true;
            let p = self.now().1;
            if let Some(x) = self.r.para.last_mut() {
                *x = p;
            }
        }
    }
}

fn color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_owned() };
        let n = u32::from_str_radix(&h, 16).ok().filter(|_| h.len() == 6)?;
        return Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    if let Some(v) = s.strip_prefix("rgb(").and_then(|x| x.strip_suffix(')')) {
        let v: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        return v.try_into().ok();
    }
    Some(match s.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "gray" | "grey" => [128, 128, 128],
        "orange" => [255, 165, 0],
        "navy" => [0, 0, 128],
        "teal" => [0, 128, 128],
        "purple" => [128, 0, 128],
        _ => return None,
    })
}

impl Eat for Read {
    fn text(&mut self, s: &str) {
        if self.silent.is_some() {
            return;
        }
        let l = self.now().0;
        for c in s.chars() {
            if c == '\u{a0}' {
                self.begin();
                self.push(' ', l);
                self.space = false;
            } else if c.is_whitespace() {
                if !self.space && self.begun {
                    self.push(' ', l);
                }
                self.space = true;
            } else if !c.is_control() && c != PIC {
                self.begin();
                self.push(c, l);
                self.space = false;
            }
        }
    }

    fn tag(&mut self, t: &Tag) {
        let n = &*t.name;
        if let Some(s) = &self.silent {
            if t.kind == TagKind::EndTag && s == n {
                self.silent = None;
            }
            return;
        }
        if SILENT.contains(&n) {
            if t.kind == TagKind::StartTag && !t.self_closing {
                self.silent = Some(n.to_owned());
            }
            return;
        }
        let block = matches!(n, "div" | "p" | "li" | "ul" | "ol" | "table" | "tr" | "h1" | "h2" | "h3" | "h4" | "center" | "blockquote" | "address" | "pre");
        if t.kind == TagKind::EndTag {
            if block {
                self.line();
            }
            if let Some(i) = self.open.iter().rposition(|o| o.0 == n) {
                self.open.truncate(i);
            }
            if matches!(n, "td" | "th") {
                self.text(" ");
            }
            return;
        }
        if block {
            self.line();
        }
        let (mut l, mut p) = self.now();
        match n {
            "br" => {
                self.begin();
                self.line();
                return;
            }
            "img" => {
                let w = attr(t, "width").and_then(|w| w.trim().trim_end_matches("px").parse().ok()).unwrap_or(0u32).min(1_200);
                if let Some(id) = attr(t, "src").and_then(|s| s.trim().strip_prefix("cid:")) {
                    let id = id.split('@').next().unwrap_or_default().to_owned();
                    self.line();
                    self.begin();
                    self.r.pics.push((id, w));
                    self.push(PIC, Look { pic: self.r.pics.len() as u16, ..Default::default() });
                    self.line();
                }
                return;
            }
            "hr" => {
                self.simple = false;
                self.line();
                return;
            }
            "b" | "strong" | "th" => l.bold = true,
            "i" | "em" => l.italic = true,
            "u" => l.under = true,
            "code" => l.mono = true,
            "small" => l.size = 1,
            "big" => l.size = 2,
            "h1" | "h2" => (l.bold, l.size) = (true, 3),
            "h3" | "h4" => (l.bold, l.size) = (true, 2),
            "center" => p.align = 1,
            "ul" => p.list = 1,
            "ol" => p.list = 2,
            "a" => {
                if let Some(u) = attr(t, "href").and_then(guess).filter(|_| self.r.links.len() < 1_000) {
                    self.r.links.push(u);
                    l.link = self.r.links.len() as u16;
                }
            }
            "div" | "p" | "span" | "li" | "font" | "body" | "html" => {}
            _ => self.simple = false,
        }
        if let Some(c) = attr(t, "color").and_then(color) {
            l.color = Some(c);
        }
        match attr(t, "align") {
            Some("center") => p.align = 1,
            Some("right") => p.align = 2,
            _ => {}
        }
        for x in attr(t, "style").unwrap_or_default().split(';') {
            let Some((k, v)) = x.split_once(':') else { continue };
            let v = v.trim().to_ascii_lowercase();
            match k.trim().to_ascii_lowercase().as_str() {
                "color" => l.color = color(&v).or(l.color),
                "text-align" => p.align = ["left", "center", "right"].iter().position(|a| *a == v).unwrap_or(0) as u8,
                "font-weight" => l.bold = v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600),
                "font-style" => l.italic = v == "italic",
                "text-decoration" => l.under = v.contains("underline"),
                "font-size" => {
                    if let Ok(s) = v.trim_end_matches("px").trim_end_matches("pt").parse::<f32>() {
                        l.size = if s < 13.5 { 1 } else if s < 17.5 { 0 } else if s < 23.0 { 2 } else { 3 };
                    }
                }
                _ => self.simple = false,
            }
        }
        if self.open.len() < 200 {
            self.open.push((n.to_owned(), l, p));
        }
    }
}

/// Reads HTML into the editor. The second value says whether everything
/// could be taken over.
pub fn read(html: &str) -> (Rich, bool) {
    let mut r = walk(html, Read { simple: true, space: true, ..Default::default() });
    while r.r.text.ends_with('\n') && r.r.para.len() > 1 {
        r.r.text.pop();
        r.r.look.pop();
        r.r.para.pop();
    }
    // Spaces at the end of lines come from the way the source is written.
    (r.r, r.simple)
}

/// The text of a message as HTML, with quotes and links.
fn message(text: &str, depth: u8) -> String {
    let mut out = String::new();
    let mut quote: Vec<&str> = Vec::new();
    let close = |q: &mut Vec<&str>, out: &mut String| {
        if !q.is_empty() {
            let inner: Vec<&str> = q.iter().map(|l| l[1..].strip_prefix(' ').unwrap_or(&l[1..])).collect();
            *out += &format!("<blockquote style=\"margin:0 0 0 6px;padding:0 0 0 10px;border-left:2px solid #999999\">{}</blockquote>\n", message(&inner.join("\n"), depth + 1));
            q.clear();
        }
    };
    for l in text.split('\n') {
        if l.starts_with('>') && depth < 20 {
            quote.push(l);
            continue;
        }
        close(&mut quote, &mut out);
        out += "<div>";
        let mut rest = l;
        while let Some(at) = web(rest) {
            let end = rest[at..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).map_or(rest.len(), |e| at + e);
            let u = rest[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'']);
            out += &escape(&rest[..at]);
            match link(u) {
                Some(x) => out += &format!("<a href=\"{}\">{}</a>", escape(&x), escape(u)),
                None => out += &escape(u),
            }
            rest = &rest[at + u.len()..];
        }
        out += &escape(rest).replace("  ", " &nbsp;").replace("  ", " &nbsp;");
        out += if l.is_empty() { "<br></div>\n" } else { "</div>\n" };
    }
    close(&mut quote, &mut out);
    out
}

/// Text and HTML of a message with this signature. `quote` is the line that
/// introduces the quoted message; the signature stands above it.
pub fn join(body: &str, s: &Sign, quote: &str) -> (String, Option<String>) {
    let at = if quote.is_empty() { None } else { body.match_indices(quote).map(|m| m.0).filter(|i| *i == 0 || body[..*i].ends_with('\n')).last() };
    let (own, old) = at.map_or((body, ""), |i| body.split_at(i));
    let own = own.trim_end();
    let (r, simple) = read(&s.html);
    let words = r.words();
    let mut text = own.to_owned();
    if !words.is_empty() {
        text += &format!("\n\n-- \n{words}");
    }
    if !old.is_empty() {
        text += &format!("\n\n{old}");
    }
    if r.is_plain() && simple {
        return (text, None);
    }
    let known = |id: &str| s.pics.iter().find(|p| p.id == id.split('@').next().unwrap_or_default()).map(|p| cid(&p.id));
    let sig = clean(&s.html, &known).0;
    let mut h = String::from("<!DOCTYPE html>\n<html><body style=\"font-family:sans-serif;font-size:15px\">\n");
    h += &message(own, 0);
    h += &format!("<div><br></div>\n<div>\n{sig}\n</div>\n");
    if !old.is_empty() {
        h += "<div><br></div>\n";
        h += &message(old, 0);
    }
    h += "</body></html>\n";
    (text, Some(h))
}

/// Text and HTML of a designed letter. The signature stands above the line
/// that introduces the quoted message.
pub fn letter(r: &Rich, pics: &[Attached], s: Option<&Sign>, quote: &str) -> (String, String) {
    let r = r.calm();
    let lines: Vec<&str> = r.text.split('\n').collect();
    let at = (!quote.is_empty()).then(|| lines.iter().rposition(|l| l.starts_with(quote))).flatten().unwrap_or(lines.len());
    let end = lines[..at].iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
    let (own, old) = (r.part(0, end, |_| 0), r.part(at, lines.len(), |_| 0));
    let known = |id: &str| pics.iter().chain(s.iter().flat_map(|s| &s.pics)).find(|p| p.id == id.split('@').next().unwrap_or_default()).map(|p| cid(&p.id));
    let mut text = own.words();
    let mut h = String::from("<!DOCTYPE html>\n<html><body style=\"font-family:sans-serif;font-size:15px\">\n");
    h += &clean(&own.flow(0), &known).0;
    if let Some(s) = s {
        let words = read(&s.html).0.words();
        if !words.is_empty() {
            text += &format!("\n\n-- \n{words}");
        }
        h += &format!("<div><br></div>\n<div>\n{}\n</div>\n", clean(&s.html, &known).0);
    }
    if at < lines.len() {
        text += &format!("\n\n{}", old.words());
        h += "<div><br></div>\n";
        h += &clean(&old.flow(0), &known).0;
    }
    h += "</body></html>\n";
    (text, h)
}

/// Name of a picture inside a message.
pub fn cid(id: &str) -> String {
    format!("{id}@signature")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Rich {
        let mut r = Rich::plain("Alexa Test\n📞 0851 123\nwww.a.de");
        r.style(0, 10, |l| l.bold = true);
        r.links.push("https://www.a.de/".into());
        r.style(22, 30, |l| l.link = 1);
        r.para[0].align = 1;
        r.para[1].list = 1;
        r
    }

    #[test]
    fn there_and_back() {
        let mut r = sample();
        assert_eq!(r.words(), "Alexa Test\n• 📞 0851 123\nwww.a.de");
        let i = r.picture(10, "abc", 300);
        assert_eq!(i, 13);
        let (b, simple) = read(&r.html());
        assert!(simple);
        assert_eq!((b.text.replace("\n\n", "\n"), b.pics.clone(), b.links.clone()), (r.text.replace("\n\n", "\n"), r.pics.clone(), r.links.clone()));
        assert_eq!(read(&b.html()).0, b);
    }

    #[test]
    fn typing_keeps_the_looks() {
        let mut r = sample();
        r.sync("Alexa M. Test\n📞 0851 123\nwww.a.de");
        assert!(r.look[..13].iter().all(|l| l.bold) && !r.look[13].bold);
        r.sync("Alexa M. Test\nx\n📞 0851 123\nwww.a.de");
        assert_eq!((r.para.len(), r.para[1].align, r.para[2].list), (4, 0, 1));
        r.sync("");
        assert_eq!((r.look.len(), r.para.len()), (0, 1));
        // Any order of changes keeps the numbers right.
        for s in ["a\nb\n", "\n\n\n", "b", "ab\nab\nab", "ab\nab", "😀\n😀😀"] {
            r.sync(s);
            assert_eq!((r.look.len(), r.para.len()), (s.chars().count(), s.split('\n').count()), "{s:?}");
            r.put(1, 2, "x\ny");
            assert_eq!((r.look.len(), r.para.len()), (r.text.chars().count(), r.text.split('\n').count()));
        }
    }

    #[test]
    fn nothing_dangerous_goes_out() {
        let c = |h: &str| clean(h, &|i| (i == "ok").then(|| "ok@x".to_owned()));
        assert_eq!(c("<b onclick=x()>a</b><script>alert(1)</script>c"), ("<b>a</b>c".into(), true));
        assert_eq!(c("<img src=http://x/t.gif><img src='cid:ok' width=5>").0, "<img src=\"cid:ok@x\" width=\"5\">");
        assert_eq!(c("<a href='javascript:alert(1)'>x</a>").0, "<a>x</a>");
        assert_eq!(c("<p style=\"color:red;background:url(http://x)\">x").0, "<p style=\"color:red\">x</p>");
        assert_eq!(c("</div></body>a<div><table><tr><td>b").0, "a<div><table><tr><td>b</td></tr></table></div>");
        assert_eq!(c("a &lt;script&gt; \"").0, "a &lt;script&gt; &quot;");
        assert_eq!(c("<svg><script>x</script></svg>y").0, "y");
        assert!(!c("<table border=0><tr><td><b>a</b></td></tr></table>").1);
    }

    #[test]
    fn placed_above_the_quote() {
        let s = Sign { html: "<b>Alexa</b>".into(), ..Default::default() };
        let (t, h) = join("Hallo\n\nAm Mo schrieb X:\n> alt <x>\n>> älter", &s, "Am Mo schrieb X:");
        assert_eq!(t, "Hallo\n\n-- \nAlexa\n\nAm Mo schrieb X:\n> alt <x>\n>> älter");
        let h = h.unwrap();
        assert!(h.find("<b>Alexa</b>").unwrap() < h.find("Am Mo").unwrap() && h.contains("alt &lt;x&gt;") && h.matches("<blockquote").count() == 2);
        // Without any design there is only text.
        assert_eq!(join("Hi", &Sign { html: Rich::plain("Alexa\nBerlin").html(), ..Default::default() }, ""), ("Hi\n\n-- \nAlexa\nBerlin".into(), None));
    }

    #[test]
    fn a_designed_letter() {
        let mut r = Rich::plain("Hallo Lena,\nschau auf www.a.de vorbei\n\n\nAm Mo schrieb X:\n> alt <x>\n>> älter\nJa!");
        r.style(6, 10, |l| l.bold = true);
        r.style(51, 53, |l| l.color = Some([255, 0, 0]));
        let d = r.design().unwrap();
        let d: Design = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(Rich::with(&r.text, Some(&d)), r);
        assert!(Rich::plain("a\nb").design().is_none());
        // A damaged design never breaks the numbers.
        let odd = Rich::with("ab\nc", Some(&Design { look: vec![(u32::MAX, Look { bold: true, link: 9, pic: 9, ..Default::default() })], para: vec![], ..Default::default() }));
        assert_eq!((odd.look.len(), odd.para.len()), (4, 2));
        let i = r.picture(11, "pic1", 200);
        assert_eq!(i, 14);
        let pics = [Attached { id: "pic1".into(), ..Default::default() }];
        let s = Sign { html: "<i>Alexa</i>".into(), ..Default::default() };
        let (t, h) = letter(&r, &pics, Some(&s), "Am Mo schrieb X:");
        assert!(t.starts_with("Hallo Lena,\n") && t.contains("vorbei\n\n-- \nAlexa\n\nAm Mo schrieb X:\n> alt <x>\n>> älter\nJa!") && !t.contains(PIC), "{t}");
        assert!(h.contains("<b>Lena</b>") && h.contains("<a href=\"https://www.a.de/\">www.a.de</a>") && h.contains("cid:pic1@signature") && h.matches("<blockquote").count() == 2 && h.contains("alt &lt;x&gt;"), "{h}");
        assert!(h.find("<i>Alexa</i>").unwrap() < h.find("Am Mo").unwrap());
        // A picture that does not belong to the letter is left out.
        assert!(!letter(&r, &[], None, "").1.contains("<img"));
        let (t, h) = letter(&odd, &[], None, "");
        assert!(t == "ab\nc" && !h.contains("<a "));
        letter(&Rich::plain("\u{1}\n\0"), &[], None, "x");
        let h = letter(&Rich::plain("(http://ä.de/ü) üwww.x.de  www.b.de, https:// www."), &[], None, "").1;
        assert!(h.matches("<a ").count() == 2 && h.contains(">http://ä.de/ü</a>)") && h.contains(">www.b.de</a>,"), "{h}");
    }

    #[test]
    fn links_are_completed() {
        assert_eq!(guess("www.a.de").unwrap(), "https://www.a.de/");
        assert_eq!(guess("me@a.de").unwrap(), "mailto:me@a.de");
        assert_eq!(guess("+49 851 / 123").unwrap(), "tel:+49851123");
        assert!(guess("javascript:alert(1)").is_none() && guess("hallo").is_none() && guess("file:///etc/passwd").is_none());
    }
}
