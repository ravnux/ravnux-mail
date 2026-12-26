#!/usr/bin/env python3
"""Local mail server with sample messages for testing. Author: RAVNUX

Starts Dovecot on 127.0.0.1:9993 with its own certificate authority and a DNS
server on 127.0.0.1:5353 that answers for the sample domains. Messages can
be sent through port 9465 (TLS) and 9587 (STARTTLS), they end up in DIR/sent.
usage: testserver.py DIR
"""
import base64, os, pwd, shutil, subprocess, sys, time
from datetime import datetime, timedelta, timezone
from email.message import EmailMessage
from email.utils import format_datetime
import dkim
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from dnslib import MX, QTYPE, RR, TXT, RCODE
from dnslib.server import BaseResolver, DNSServer

D = os.path.abspath(sys.argv[1])
shutil.rmtree(D, ignore_errors=True)
os.makedirs(D)
run = lambda *a: subprocess.run(a, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, cwd=D)
run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-days", "30", "-subj", "/CN=Test CA", "-addext", "basicConstraints=critical,CA:TRUE")
run("openssl", "req", "-newkey", "rsa:2048", "-nodes", "-keyout", "srv.key", "-out", "srv.csr", "-subj", "/CN=imap.example.org")
open(f"{D}/ext", "w").write("subjectAltName=DNS:imap.example.org,DNS:localhost\n")
run("openssl", "x509", "-req", "-in", "srv.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "30", "-extfile", "ext", "-out", "srv.pem")

key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
pem = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.TraditionalOpenSSL, serialization.NoEncryption())
pub = base64.b64encode(key.public_key().public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)).decode()
SIGNED = ["example.com", "example.net", "wochenblatt.example", "buecherei.example", "example.org"]


class Zone(BaseResolver):
    def resolve(self, request, handler):
        r = request.reply()
        n = str(request.q.qname).rstrip(".").lower()
        if any(n == f"s1._domainkey.{d}" for d in SIGNED):
            v = f"v=DKIM1; k=rsa; p={pub}"
            r.add_answer(RR(request.q.qname, QTYPE.TXT, rdata=TXT([v[i:i + 250] for i in range(0, len(v), 250)]), ttl=60))
        elif n == "meinedomain.de" and request.q.qtype == QTYPE.MX:
            r.add_answer(RR(request.q.qname, QTYPE.MX, rdata=MX("mx00.ionos.de", 10), ttl=60))
        elif n == "_dmarc.paketdienst.example":
            r.add_answer(RR(request.q.qname, QTYPE.TXT, rdata=TXT("v=DMARC1; p=reject"), ttl=60))
        else:
            r.header.rcode = RCODE.NXDOMAIN
        return r


now = datetime.now(timezone.utc).astimezone()


def mail(name, addr, subject, text, ago, html=None, sign=True, files=(), change=False, reply=None):
    m = EmailMessage()
    m["From"] = f"{name} <{addr}>"
    m["To"] = "ich@example.org"
    m["Subject"] = subject
    m["Date"] = format_datetime(now - ago)
    m["Message-ID"] = f"<{abs(hash(subject))}@{addr.split('@')[1]}>"
    if reply:
        m["Reply-To"] = reply
    m.set_content(text)
    if html:
        m.add_alternative(html, subtype="html")
    for n, t, data in files:
        a, b = t.split("/")
        m.add_attachment(data, maintype=a, subtype=b, filename=n)
    raw = m.as_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
    if sign:
        raw = dkim.sign(raw, b"s1", addr.split("@")[1].encode(), pem, include_headers=[b"from", b"to", b"subject", b"date"]) + raw
    return raw.replace(b"Hallo", b"Hallo!") if change else raw


H = timedelta(hours=1)
M = timedelta(minutes=1)
box = [
    (mail("Lena Hofer", "lena@example.com", "Wanderung am Samstag", "Hallo,\n\nTreffpunkt ist um 9 Uhr am Parkplatz oben. Ich bringe Tee und Kuchen mit, du brauchst nur feste Schuhe.\n\nFalls es stark schneit, verschieben wir auf Sonntag. Die Karte: https://example.com/karte?tour=7&utm_source=mail\n\nBis dann, Lena", 12 * M), ""),
    (mail("Paketdienst DHL", "service@zahlung-jetzt.example", "Ihr Paket wartet: Gebühr offen", "Bezahlen Sie", 95 * M, html="<html><body><h2>Ihre Sendung konnte nicht zugestellt werden</h2><p>Sehr geehrter Kunde,</p><p>bezahlen Sie <b>1,99 €</b> innerhalb von 24 Stunden, sonst geht das Paket zurück.</p><p><a href='https://zahlung-jetzt.example/login?id=77'>www.dhl.de/sendung-verfolgen</a></p><img src='https://zahlung-jetzt.example/o.gif' width=1 height=1><script>alert(1)</script></body></html>", sign=False, reply="kasse@andere-domain.example"), ""),
    (mail("Linux Wochenblatt", "post@wochenblatt.example", "Neu im Kernel und fünf Tipps für die Shell", "Diese Woche", 4 * H, html="<div style='display:none'>Vorschau</div><h1>Neu im Kernel und fünf Tipps für die Shell</h1><img src='https://wochenblatt.example/kopf.png' width=600 height=200><p>Diese Woche: schnellere Dateisysteme, ein Blick in den neuen Kernel und fünf Tipps für die Shell.</p><ul><li>Btrfs prüft jetzt im Hintergrund</li><li>So findest du große Dateien in Sekunden</li><li>Alte Pakete sicher aufräumen</li></ul><p><a href='https://wochenblatt.example/ausgabe/52?utm_campaign=kw52'>Den ganzen Beitrag lesen</a></p><img src='https://t.wochenblatt.example/a' width=1 height=1><img src='https://t.wochenblatt.example/b' width=1 height=1>"), ""),
    (mail("Jonas Reiter", "jonas@example.net", "Rechnung für die Werkstatt", "Servus,\n\nim Anhang die Rechnung als PDF. Zahlung bitte bis Ende Januar.\n\nDanke dir, Jonas", 22 * H, files=[("Rechnung-Werkstatt.pdf", "application/pdf", b"%PDF-1.4 " + b"x" * 184000)]), "S"),
    (mail("Stadtbücherei", "info@buecherei.example", "Dein Buch liegt bereit", "Guten Tag,\n\ndas vorbestellte Buch liegt für dich bereit. Du kannst es bis 8. Januar abholen.", 27 * H), "S"),
    (mail("Bewerbung", "kontakt@unbekannt.example", "Unterlagen", "Hallo, anbei meine Unterlagen.", 50 * H, sign=False, files=[("Lebenslauf.pdf.exe", "application/octet-stream", b"MZ" + b"\0" * 900)]), "S"),
    (mail("Mara Lindner", "mara@example.org", "Geändert", "Hallo, dieser Text wurde unterwegs verändert.", 74 * H, change=True), "S"),
]
for i in range(60):
    box.append((mail("Verein", "verein@example.org", f"Rundbrief {60 - i}", f"Liebe Mitglieder, das ist Rundbrief Nummer {60 - i}.", timedelta(days=5 + i * 3)), "S"))

md = f"{D}/mail"
for f in ["", ".Sent", ".Entw&APw-rfe", ".Vereine.Fu&AN8-ball"]:
    for s in ("cur", "new", "tmp"):
        os.makedirs(f"{md}/{f}/{s}")
for i, (raw, flags) in enumerate(reversed(box)):
    open(f"{md}/cur/{1700000000 + i}.M{i}.test:2,{flags}", "wb").write(raw)
open(f"{md}/.Sent/cur/1700000000.M1.test:2,S", "wb").write(mail("Ich", "ich@example.org", "Re: Wanderung am Samstag", "Bin dabei!", 5 * M))
u = pwd.getpwnam("nobody")
for r, ds, fs in os.walk(D):
    for x in [r] + [os.path.join(r, f) for f in fs]:
        os.chown(x, u.pw_uid, u.pw_gid)
open(f"{D}/users", "w").write("ich@example.org:{PLAIN}test pass\"wört 1\n")
open(f"{D}/dovecot.conf", "w").write(f"""
base_dir = {D}/run
log_path = {D}/log
protocols = imap
listen = 127.0.0.1
ssl = required
ssl_cert = <{D}/srv.pem
ssl_key = <{D}/srv.key
mail_location = maildir:{md}
mail_uid = {u.pw_uid}
mail_gid = {u.pw_gid}
first_valid_uid = 1
last_valid_uid = 0
mail_debug = yes
service imap-login {{
  inet_listener imap {{
    port = 0
  }}
  inet_listener imaps {{
    port = 9993
    ssl = yes
  }}
}}
passdb {{
  driver = passwd-file
  args = scheme=PLAIN username_format=%u {D}/users
}}
userdb {{
  driver = static
  args = uid={u.pw_uid} gid={u.pw_gid} home={D}
}}
""")
os.chmod(D, 0o755)
from aiosmtpd.controller import Controller
from aiosmtpd.smtp import AuthResult


class Keep:
    """Stores every message that was sent, with its envelope."""

    async def handle_RCPT(self, server, session, envelope, address, options):
        if address.startswith("weg@"):
            return "550 No such user"
        envelope.rcpt_tos.append(address)
        return "250 OK"

    async def handle_DATA(self, server, session, envelope):
        n = len(os.listdir(f"{D}/sent"))
        head = f"HELO {session.host_name}\nFROM {envelope.mail_from}\nTO {' '.join(envelope.rcpt_tos)}\n\n".encode()
        open(f"{D}/sent/{n}.eml", "wb").write(head + envelope.original_content)
        return "250 OK"


def login(server, session, envelope, mechanism, auth):
    good = auth.login == b"ich@example.org" and auth.password == "test pass\"wört 1".encode()
    return AuthResult(success=good)


import ssl
os.makedirs(f"{D}/sent")
ctx = ssl.create_default_context(ssl.Purpose.CLIENT_AUTH)
ctx.load_cert_chain(f"{D}/srv.pem", f"{D}/srv.key")
kw = dict(authenticator=login, auth_required=True, decode_data=False)
Controller(Keep(), hostname="127.0.0.1", port=9465, ssl_context=ctx, auth_require_tls=False, **kw).start()
Controller(Keep(), hostname="127.0.0.1", port=9587, tls_context=ctx, require_starttls=True, **kw).start()
DNSServer(Zone(), port=int(os.environ.get("DNS_PORT", "5353")), address="127.0.0.1").start_thread()
subprocess.Popen(["dovecot", "-F", "-c", f"{D}/dovecot.conf"])
print("ready", flush=True)
while True:
    time.sleep(1000)
