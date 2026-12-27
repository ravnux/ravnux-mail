RAVNUX Mail - a mail program for Windows that puts safety first
Author: RAVNUX

INSTALL
  Start RAVNUX-Mail-Setup and follow the window. No administrator is needed.

WITHOUT INSTALLING
  Unpack the ZIP file and start ravnux-mail.exe.

UNINSTALL
  Settings of Windows > Apps > RAVNUX Mail > Uninstall. You decide whether
  your messages and accounts are removed from this computer as well.

WHERE YOUR MESSAGES ARE
  Encrypted in %LOCALAPPDATA%\RAVNUX Mail. The key is kept by the Windows
  Credential Manager, or you choose your own password.

ATTACHMENTS
  Every attached file is examined from the inside: programs in disguise,
  macros, scripts, traps. The virus scanner of Windows is asked as well.
  Files are shown in a locked-in process that has neither network nor access
  to your files. What you download is marked as coming from the internet.

IN THE BACKGROUND
  When you close the window, RAVNUX Mail keeps running and tells you about
  new mail. The symbol in the taskbar or a second start brings the window
  back. Quit with Ctrl Q.

UPDATES
  RAVNUX Mail asks GitHub whether there is a new version and tells you. It
  never installs anything by itself.

REQUIREMENTS
  Windows 10 or 11, 64 or 32 bit.

OPTIONS
  RAVNUX-Mail-Setup:  --silent        install without a window
  ravnux-mail.exe:    --no-intro      skip the start animation
                      --background    start without a window
                      --uninstall     remove the program
                      mailto:...      write a message to this address
                      --lang de|en|fr|es|it|pt|nl|pl|tr|ru
