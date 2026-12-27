//! Exchanges messages with GnuPG in both directions.
//! cargo test -p ravnux-mail-core --test gnupg -- --ignored

use ravnux_mail_core::compose::{self, Draft};
use ravnux_mail_core::message;
use ravnux_mail_core::pgp::{self, Keys, Signed};
use ravnux_mail_core::store::Account;
use std::io::Write;
use std::process::{Command, Stdio};

struct Gpg(std::path::PathBuf);

impl Gpg {
    fn run(&self, args: &[&str], input: &[u8]) -> (bool, Vec<u8>, String) {
        let mut c = Command::new("gpg").args(["--batch", "--utf8-strings", "--display-charset", "utf-8", "--yes", "--no-tty", "--trust-model", "always", "--pinentry-mode", "loopback"]).args(args).env("GNUPGHOME", &self.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input).unwrap();
        let o = c.wait_with_output().unwrap();
        (o.status.success(), o.stdout, String::from_utf8_lossy(&o.stderr).into_owned())
    }

    fn ok(&self, args: &[&str], input: &[u8]) -> Vec<u8> {
        let r = self.run(args, input);
        assert!(r.0, "{args:?}: {}", r.2);
        r.1
    }
}

fn people(raw: &[u8]) -> Vec<pgp::Person> {
    pgp::read(raw, "").unwrap_or_else(|_| panic!("keys")).1
}

fn account() -> Account {
    Account { id: "1".into(), label: String::new(), email: "me@example.org".into(), host: "h".into(), port: 993, user: String::new(), smtp: None, name: "Me".into(), reply_to: String::new(), signature: String::new(), sign_new_only: false, sign_new: String::new(), sign_answer: String::new(), microsoft: String::new() }
}

#[test]
#[ignore]
fn both_directions() {
    for (n, kind) in ["ed25519", "rsa3072", "nistp256"].into_iter().enumerate() {
        let dir = std::env::temp_dir().join(format!("gnupg-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = Command::new("chmod").arg("700").arg(&dir).status();
        let g = Gpg(dir.clone());
        let id = "Jürgen Groß <friend@example.org>";
        if kind == "ed25519" {
            g.ok(&["--passphrase", "", "--quick-gen-key", id, "default", "default", "1y"], b"");
        } else {
            g.ok(&["--passphrase", "", "--quick-gen-key", id, kind, "cert,sign", "1y"], b"");
            let l = String::from_utf8(g.ok(&["--with-colons", "--list-keys"], b"")).unwrap();
            let fpr = l.lines().find(|l| l.starts_with("fpr")).unwrap().split(':').nth(9).unwrap().to_owned();
            g.ok(&["--passphrase", "", "--quick-add-key", &fpr, kind, "encr", "1y"], b"");
        }
        let friend = people(&g.ok(&["--armor", "--export", "friend@example.org"], b""));
        assert_eq!((friend[0].info.name.as_str(), friend[0].info.usable), ("Jürgen Groß", true));
        assert!(friend[0].info.expires.unwrap() > friend[0].info.created);
        let me = pgp::create("Me", "me@example.org").unwrap_or_else(|e| panic!("{e}"));
        g.ok(&["--import"], me.public().unwrap().as_bytes());
        let mut k = Keys::default();
        k.add(vec![me], friend);

        // From here to GnuPG, as a text and as a whole message.
        let m = k.encrypt_mail("Grüße".into(), "me@example.org", &["friend@example.org".into()]).unwrap();
        let r = g.run(&["--decrypt"], m.as_bytes());
        assert!(r.0 && r.1 == "Grüße".as_bytes() && r.2.contains("Good signature"), "{}", r.2);
        let d = Draft { to: "friend@example.org".into(), subject: "Geheime Grüße".into(), body: "Hallo".into(), files: vec![compose::Attached { name: "a.bin".into(), kind: "application/octet-stream".into(), ..Default::default() }], ..Default::default() };
        let raw = compose::build(&d, &account(), vec![vec![7; 5000]]).unwrap().1;
        let raw = compose::seal(&raw, &k, "me@example.org", &["friend@example.org".into()]).unwrap();
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(!text.contains("Hallo") && !text.contains("Geheime") && !text.contains("a.bin"));
        let r = g.run(&["--decrypt"], pgp::block(&text, "MESSAGE").unwrap().as_bytes());
        assert!(r.0 && String::from_utf8_lossy(&r.1).contains("protected-headers=\"v1\""), "{}", r.2);
        let (v, e) = message::open(&raw, "me@example.org", Default::default(), false, &k, true).unwrap();
        let e = e.unwrap();
        assert_eq!((e.subject.as_str(), e.preview.as_str(), e.files, e.from_addr.as_str()), ("Geheime Grüße", "Hallo", 1, "me@example.org"));
        assert!(matches!(v.signed, Signed::Good { own: true, .. }) && v.files[0].data == vec![7; 5000]);
        let e = message::entry(&raw, "x@example.org", Default::default(), false);
        assert!(e.encrypted && !e.opened && e.subject == "..." && e.preview.is_empty());

        // From GnuPG to here, with and without compression and signature.
        for extra in [&["--sign"][..], &["--sign", "--compress-algo", "bzip2"], &["--compress-algo", "none"], &["--force-ocb", "--sign"]] {
            let mut a = vec!["--armor", "-r", "me@example.org"];
            a.extend(extra);
            a.push("--encrypt");
            let m = g.ok(&a, b"Subject: innen\r\nContent-Type: text/plain\r\n\r\nTag\r\n");
            let o = k.open(&m, None).unwrap_or_else(|e| panic!("{kind} {extra:?} {e}"));
            assert!(o.data.ends_with(b"Tag\r\n"));
            assert_eq!(matches!(o.signed, Signed::Good { own: false, checked: false, .. }), extra.contains(&"--sign"), "{extra:?} {:?}", o.signed);
            let mail = format!("From: Friend <friend@example.org>\r\nTo: me@example.org\r\nSubject: ...\r\nMIME-Version: 1.0\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=b\r\n\r\n--b\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--b\r\nContent-Type: application/octet-stream\r\n\r\n{}\r\n--b--\r\n", String::from_utf8(m.clone()).unwrap());
            let e = message::open(mail.as_bytes(), "me@example.org", Default::default(), false, &k, true).unwrap().1.unwrap();
            assert_eq!((e.subject.as_str(), e.preview.as_str()), ("innen", "Tag"));
            let inline = format!("From: friend@example.org\r\nSubject: s\r\n\r\n{}", String::from_utf8(m).unwrap());
            assert!(message::open(inline.as_bytes(), "me@example.org", Default::default(), false, &k, true).unwrap().1.unwrap().preview.contains("Tag"));
        }
        // A readable message with a signature beside it.
        let part = "Content-Type: text/plain; charset=utf-8\r\n\r\nVertrag\r\n";
        let sig = String::from_utf8(g.ok(&["--armor", "--detach-sign"], part.as_bytes())).unwrap();
        let mail = |p: &str| format!("From: friend@example.org\r\nMIME-Version: 1.0\r\nContent-Type: multipart/signed; protocol=\"application/pgp-signature\"; boundary=b\r\n\r\n--b\r\n{p}\r\n--b\r\nContent-Type: application/pgp-signature; name=signature.asc\r\n\r\n{sig}\r\n--b--\r\n");
        let state = |m: String| message::open(m.as_bytes(), "", Default::default(), false, &k, true).unwrap().0.signed;
        assert!(matches!(state(mail(part)), Signed::Good { .. }));
        assert_eq!(state(mail(&part.replace("Ver", "Vor"))), Signed::Bad);

        // Passwords.
        let m = g.ok(&["--symmetric", "--passphrase", "wort"], b"abc");
        assert_eq!(&k.open(&m, Some("wort")).unwrap().data[..], b"abc");
        let m = k.encrypt(b"abc".to_vec(), &[], Some("wort"), None, false).unwrap();
        assert_eq!(g.ok(&["--decrypt", "--passphrase", "wort"], &m), b"abc");

        // Backups fit into both programs.
        let b = k.own[0].backup("sicher").unwrap();
        g.ok(&["--passphrase", "sicher", "--import"], b.as_bytes());
        assert!(String::from_utf8(g.ok(&["--list-secret-keys"], b"")).unwrap().contains("me@example.org"));
        let s = g.ok(&["--armor", "--export-secret-keys", "friend@example.org"], b"");
        assert_eq!(pgp::read(&s, "").unwrap_or_else(|_| panic!("secret")).0.len(), 1);

        // A withdrawn key is not used any more.
        let rev = std::fs::read_dir(dir.join("openpgp-revocs.d")).unwrap().flatten().find(|f| std::fs::read_to_string(f.path()).unwrap().contains("friend@")).unwrap();
        let text = std::fs::read_to_string(rev.path()).unwrap().replace(":-----BEGIN", "-----BEGIN");
        g.ok(&["--import"], text.as_bytes());
        k.add(vec![], people(&g.ok(&["--export", "friend@example.org"], b"")));
        assert!(!k.knows("friend@example.org") && k.people.len() == 1);
        let _ = Command::new("gpgconf").args(["--kill", "all"]).env("GNUPGHOME", &dir).status();
        let _ = std::fs::remove_dir_all(dir);
    }
}
