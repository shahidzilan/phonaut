# Phonaut for Linux

This version has not been tried on a real computer yet. If you try it, please [say how it went](https://github.com/shahidzilan/phonaut/issues).

- **[Download the .deb](https://github.com/shahidzilan/phonaut/releases/latest/download/Phonaut-linux.deb)** (Ubuntu, Debian, Mint)
- **[Download the .rpm](https://github.com/shahidzilan/phonaut/releases/latest/download/Phonaut-linux.rpm)** (Fedora, openSUSE)

For 64-bit Intel and AMD computers with X11 or Wayland, made on Ubuntu 22.04. The processor needs AVX2, which most made since 2013 have, though some cheap ones don't.

1. Install the package, for example with `sudo apt install ./Phonaut-linux.deb` or `sudo dnf install ./Phonaut-linux.rpm`.
2. Sign out and in again.
3. Click where you want to type, hold **Right Ctrl**, talk and let go.

Good to know:

- Phonaut never goes online, so it can't update itself. **Check for updates** in Settings opens the newest version in your browser. Install that package over the old one.
- The package lets programs of the person who is signed in read the keyboards and press keys, because that is the only way to see the key and to paste on every desktop. If you don't want that, run `sudo ln -s /dev/null /etc/udev/rules.d/70-phonaut.rules`, restart, and bind a shortcut of your desktop to `phonaut --toggle` instead. Without the rule the text is copied and you paste it yourself.
- Phonaut starts when you sign in. Turn off **Start when I sign in** in Settings if you don't want that, and also before you remove the package.
- On Wayland there is no strip on the screen while you talk, because programs can't place windows there.
- If your desktop has no tray icons, like GNOME, start Phonaut again to open its window.

[Back to Phonaut](../README.md)
