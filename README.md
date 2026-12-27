<p align="center"><img src="assets/icon.png" width="128" alt="RAVNUX Mail logo"></p>
<h1 align="center">RAVNUX Mail</h1>
<p align="center"><b>📬 The mail program for Windows and Linux that puts safety first.</b><br>
Encrypted on your disk, warns about phishing, checks every attachment. No ads, no statistics.</p>

<p align="center">
<a href="https://github.com/ravnux/ravnux-mail/releases/latest"><b>⬇️ Download</b></a> ·
<a href="#-installation"><b>🚀 Installation</b></a> ·
<a href="#-first-steps"><b>👣 First steps</b></a> ·
<a href="#-screenshots"><b>📸 Screenshots</b></a>
</p>

![Inbox with a conversation and a picture](docs/inbox.png)

> 📷 All screenshots show demo data with invented people.

> 🧪 **Beta:** RAVNUX Mail is young. Keep your current mail program until you trust this one.

## ✨ Features

| | |
|---|---|
| 🛡️ **Phishing warning** | Checks whether the sender is genuine (SPF, DKIM, DMARC), compares links with their real target and locks suspicious messages |
| 📎 **Attachments** | View, download or delete with one click. Every file is examined from the inside: disguised programs, macros, scripts |
| 👁️ **Locked-in viewer** | PDF, Office files and pictures open in a separate process without internet and without access to your files |
| 🔒 **Encrypted storage** | Messages, contacts and passwords are encrypted on your computer (XChaCha20-Poly1305) |
| 🚫 **No trackers** | Pictures from the internet are never loaded, scripts and forms never run, trackers are removed from links |
| 🔑 **OpenPGP** | Create keys, encrypt and sign messages, texts and files |
| 🎨 **Formatted text** | Bold, colors, sizes, lists, links and pictures right in the message. Without them it stays plain text |
| ✍️ **Signatures** | Editor with colors, pictures, emojis and an HTML view |
| ⚡ **New mail at once** | Keeps running quietly in the background and tells you about new mail, even with the window closed |
| 💬 **Conversations** | Messages that belong together stay together, with fast search |
| 🗂️ **Order** | Rules, templates, contacts, spam filter, import and export (MBOX, VCF) |
| ↩️ **Undo** | Take back a sent message for 10 seconds, bring back deleted ones |
| 🪪 **Outlook and Microsoft 365** | After a [one-time setup](#outlook-hotmail-and-microsoft-365) sign in on the page of Microsoft in your browser. RAVNUX Mail never sees your password and only gets access to your mail |
| 🌐 **Mail providers built in** | Enter your address and the server settings are filled in for many providers worldwide |

🌍 Available in English, German, French, Spanish, Italian, Portuguese, Dutch, Polish, Turkish and Russian.

## 📸 Screenshots

| 🛡️ Phishing warning | ☠️ Dangerous attachments |
|---|---|
| ![Warning above a phishing message](docs/phishing.png) | ![Locked attachments](docs/dangerous.png) |
| 📎 **Attachments** | 👁️ **Locked-in viewer** |
| ![View, download and delete](docs/attachments.png) | ![A PDF in the viewer](docs/viewer.png) |
| ✍️ **Signature editor** | 🔒 **Safety** |
| ![Signature editor](docs/signature.png) | ![Safety page](docs/safety.png) |
| 🎨 **Formatted text** | 🌍 **10 languages** |
| ![Writing a message with a picture](docs/writing.png) | ![Choice of languages](docs/languages.png) |

## 🚀 Installation

Download the file for your system from the [latest release](https://github.com/ravnux/ravnux-mail/releases/latest):

| System | File |
|---|---|
| 🪟 **Windows 10 and 11, 64 bit** (almost every PC) | `RAVNUX-Mail-Setup-0.9.0-x64.zip` |
| 🪟 **Windows 10, 32 bit** | `RAVNUX-Mail-Setup-0.9.0-x86.zip` |
| 🐧 **Fedora, openSUSE** | `ravnux-mail-0.9.0-1.x86_64.rpm` |
| 🐧 **Debian, Ubuntu, Linux Mint, Pop!_OS** | `ravnux-mail_0.9.0_amd64.deb` |
| 🐧 **Arch, Void and all others** | `ravnux-mail-0.9.0-linux-x86_64.tar.gz` |

## 🪟 Windows

| Choose your language and install | Ready |
|---|---|
| ![The installer](docs/windows-setup.png) | ![Finished](docs/windows-ready.png) |

1. Right-click the downloaded ZIP file and choose **Extract All**.
2. Open the new folder and double-click `RAVNUX-Mail-Setup-0.9.0-x64.exe`.
3. Windows may show a blue window, because the program is new and not signed yet. Compare the checksum if you like (see below), then click **More info → Run anyway**.
4. Choose your language and click **Install**. No administrator is needed.
5. Click **Start now**. 🎉

**Update:** Start the new setup file, it replaces the old version. Your messages and accounts stay.

**Without installing:** Unpack `ravnux-mail-0.9.0-windows-x64.zip` and start `ravnux-mail.exe`.

**Uninstall:** Windows Settings → Apps → RAVNUX Mail → Uninstall. You decide whether your messages and accounts are removed too.

**Check the file (optional):** After extracting, run this in PowerShell and compare the result with `SHA256SUMS`:

```powershell
Get-FileHash .\RAVNUX-Mail-Setup-0.9.0-x64.exe
```

💡 Not sure whether you have 64 or 32 bit? Windows Settings → System → About → System type.

## 🐧 Linux

Open a terminal in your download folder and run the command for your distribution.

### 🔵 Fedora

```sh
sudo dnf install ./ravnux-mail-0.9.0-1.x86_64.rpm
```

### 🟢 openSUSE

```sh
sudo zypper install --allow-unsigned-rpm ./ravnux-mail-0.9.0-1.x86_64.rpm
```

### 🟠 Debian, Ubuntu, Linux Mint, Pop!_OS

```sh
sudo apt install ./ravnux-mail_0.9.0_amd64.deb
```

### ⚫ Arch, Void and all others

```sh
tar xf ravnux-mail-0.9.0-linux-x86_64.tar.gz
cd ravnux-mail-0.9.0-linux-x86_64
sudo ./install.sh
```

Then start **RAVNUX Mail** from your application menu. 🎉

💡 Prefer not to install it? Unpack the archive and start `./ravnux-mail`.

### ✅ Verify the download (optional)

The packages are not signed yet. Download `SHA256SUMS` as well and compare:

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

### 🗑️ Uninstall

```sh
sudo dnf remove ravnux-mail    # Fedora
sudo zypper remove ravnux-mail # openSUSE
sudo apt remove ravnux-mail    # Debian, Ubuntu, Mint
sudo ./install.sh --remove     # if you used install.sh
```

Your messages stay in `~/.local/share/ravnux-mail` until you delete that folder.

## 👣 First steps

1. Start RAVNUX Mail and choose your language with the flag.
2. Enter your name, mail address and password. The servers are filled in for you.
3. Click **Connect account**. Your messages are loaded and stored encrypted.

💡 Closing the window keeps RAVNUX Mail running, so you hear about new mail. A symbol in the taskbar or panel brings it back (on GNOME this needs the AppIndicator extension, or just start RAVNUX Mail again). Quit with **Ctrl Q**, or change this under **Settings → Notifications**. There you can also let it start with the computer.

**Some providers need one step first:**

| Provider | What to do |
|---|---|
| **Gmail** | Turn on 2-Step Verification, then create an [app password](https://myaccount.google.com/apppasswords) and use it instead of your normal password |
| **GMX, WEB.DE** | Allow access by IMAP in the settings of your mailbox on the website |
| **iCloud, Yahoo and others** | Create an app password in the security settings of your account |
| **Outlook, Hotmail, Microsoft 365** | Needs a one-time setup at Microsoft, [see below](#outlook-hotmail-and-microsoft-365) |

### Outlook, Hotmail and Microsoft 365

Microsoft only lets programs in that are registered there. For now everyone registers their own copy, once:

1. Open [entra.microsoft.com](https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade) and sign in. Microsoft requires a free Azure account for this and asks for a credit or debit card to verify you.
2. Click **App registrations → New registration** and enter the name `RAVNUX Mail`.
3. For the account types choose **Any Entra ID Tenant + Personal Microsoft accounts**.
4. For **Redirect URI** choose **Public client/native (mobile & desktop)** and enter `http://localhost`.
5. Click **Register** and copy the **Application (client) ID**. It is not a secret, and you do not need a client secret.
6. In RAVNUX Mail enter your address, paste the ID and click **Sign in with Microsoft**. Your browser does the rest, RAVNUX Mail never sees your password.

![Adding an Outlook account](docs/microsoft.png)

No messages? Allow IMAP on outlook.com under Settings → Mail → Forwarding and IMAP. At a company or school the administrator may have to agree.

## 🧪 What is still missing

- Sign-in at Microsoft without registering the program yourself
- Accounts work by IMAP only, not by POP3
- Notices and rules only work while RAVNUX Mail is running
- The search covers messages stored on your computer
- There is no calendar

Found a bug? Please [open an issue](https://github.com/ravnux/ravnux-mail/issues). Never post passwords, private messages or keys there. For security problems see [SECURITY.md](SECURITY.md).

## 🔐 Privacy

RAVNUX Mail talks to your mail servers, to the DNS for checking senders and, if you allow it, to GitHub to look for updates. With OpenPGP it also asks the provider of the recipient for a key. While setting up an unknown address it looks for the server settings at that provider. With an Outlook, Hotmail or Microsoft 365 account it asks Microsoft to renew its access. You can withdraw this access in your Microsoft account at any time. There are no statistics and no advertising.

## 📋 Requirements

| | |
|---|---|
| 🪟 **Windows** | Windows 10 or 11, 64 or 32 bit. The key is kept in the Windows Credential Manager or you choose a password. The virus scanner of Windows checks attachments too. |
| 🐧 **Linux** | 64-bit PC (x86_64), glibc 2.17 or newer, OpenGL or OpenGL ES, X11 or Wayland. A keyring (GNOME Keyring, KWallet, KeePassXC) is used when there is one, otherwise you choose a password. If the virus scanner ClamAV is running, it checks attachments too. |

## 🛠️ Build it yourself

```sh
cargo build --release        # for your own system
cargo test
sh packaging/build.sh        # Linux packages
sh packaging/build-windows.sh # Windows packages, built on Linux
```

## 🙏 Third-party parts

Barlow, Cinzel Decorative and Noto Color Emoji (SIL Open Font License) and server data from the Thunderbird autoconfig database (Mozilla Public License 2.0). The license texts, including those of all Rust packages, are in [`assets`](assets).

---

<p align="center">© 2026 RAVNUX</p>
