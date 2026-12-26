RAVNUX Mail - a mail program for Linux that puts safety first
Author: RAVNUX

INSTALL
  sudo ./install.sh
  Then open "RAVNUX Mail" from your application menu.

WITHOUT INSTALLING
  ./ravnux-mail

UNINSTALL
  sudo ./install.sh --remove
  Your messages stay in ~/.local/share/ravnux-mail until you delete them.

YOUR MESSAGES STAY SAFE
  RAVNUX Mail only deletes and moves what you choose yourself. Deleted
  messages go to the trash first and can be taken back for some seconds.
  Deleting for good always needs a second yes.

ATTACHMENTS
  Every attached file is examined from the inside: programs in disguise,
  macros, scripts, traps. If the virus scanner ClamAV is running (clamd), it
  is asked as well. Files are shown in a locked-in process that has neither
  network nor access to your files. Deleting an attachment keeps the message;
  the original goes to the trash.

IN THE BACKGROUND
  When you close the window, RAVNUX Mail keeps running and tells you about
  new mail. The symbol in the panel or a second start brings the window back.
  Quit with Ctrl Q. Switch it off, or let it start with the computer, in the
  settings under "Notifications".

SIGNATURES, TEMPLATES, RULES, CONTACTS
  Everything about them is in the settings. Pictures in a signature travel
  inside the message, nothing is loaded from the internet. Rules work while
  RAVNUX Mail is running. "Mail export" writes MBOX files without encryption,
  so keep them safe.

OPENPGP
  Switch it on under "Safety". Then create a key and make a backup of it:
  without the key nobody can ever read your encrypted messages again.
  Never give the file named SECRET to anyone.

UPDATES
  RAVNUX Mail asks GitHub whether there is a new version and tells you. It
  never installs anything by itself. How often is up to you, see "Safety".

REQUIREMENTS
  64-bit PC (x86_64), glibc 2.17 or newer, OpenGL or OpenGL ES, and the
  package ca-certificates. A keyring (GNOME Keyring, KWallet, KeePassXC) is
  used when there is one, otherwise you choose a password.

OPTIONS
  --no-intro      skip the start animation
  --background    start without a window
  mailto:...      write a message to this address
  --lang de|en|fr|es|it|pt|nl|pl|tr|ru
