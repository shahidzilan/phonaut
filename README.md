# Phonaut

Hold a key, talk, and your words are typed. In any program, on Windows, macOS and Linux.

The speech model is part of the app and runs on your own computer. There is no server, no account and no subscription.

![Phonaut's window: the line a voice draws on the left, the written words on the right](docs/window.png)

## Download

| Your computer | |
| --- | --- |
| **Windows** 10 and 11 | [Download for Windows](docs/windows.md) |
| **Mac** with macOS 12 or newer | [Download for Mac](docs/mac.md) |
| **Linux** with X11 or Wayland | [Download for Linux](docs/linux.md) |

Each page has the file and the steps to install it. It is about 350 MB, because the speech model is inside.

So far only the Windows version has been tried on a real computer. The Mac and Linux versions are made from the same code but still need a first tester.

## How to use it

| Do this | and this happens |
| --- | --- |
| Hold **Right Ctrl** (**Right Option** on a Mac), talk, let go | Your words are typed where your cursor is |
| Double-tap the key | It keeps listening without holding. One more tap ends it |
| Press **Esc** while talking | Nothing is typed |
| Say "new line" or "new paragraph" between two pauses | The text breaks there |

- **Your words show up** in a small bar at the top of the screen while you talk. They are a first guess, and the text that is typed comes from everything you said. On Wayland there is no bar.
- **It starts with your computer,** without a window. Turn that off in the setup or in Settings, Start when I sign in.
- **Another key.** Settings, Key to hold. Any function key works, and so do combinations like Ctrl + Space.
- **A name comes out wrong.** Add it on the Dictionary page once. Close misspellings and words that sound the same are corrected too. For a name that isn't in Latin letters, also enter how it comes out wrong, because only exactly that is replaced.
- **Ums and false starts** are left out. Turn that off in Settings to get every word as you said it.

It understands English, French, German, Italian, Spanish, Portuguese, Greek, Dutch, Polish, Chinese, Japanese, Korean, Vietnamese and Arabic. It can detect the language, but choosing one in Settings is steadier.

## Private by design

- Your voice is turned into text on your computer. Sound is never saved.
- Phonaut doesn't connect to the internet. On Windows its window is drawn by Microsoft's web view, which by itself looks for updates and asks Microsoft about your Windows account. Phonaut turns that off, and also has Windows hold back anything the web view might still try to send.
- The last 200 dictations are kept as text so you can copy them again. You can turn that off, or delete them all, in Settings.
- To type, Phonaut puts the text on the clipboard for a moment, presses paste, and puts back what was there before.

Your settings and dictations are two files in one folder: `%APPDATA%\com.phonaut.desktop` on Windows, `~/Library/Application Support/com.phonaut.desktop` on a Mac, `~/.local/share/com.phonaut.desktop` on Linux. On a work computer with a roaming profile, Windows also copies that folder to the company’s server.

## Build it

You need [Rust](https://rustup.rs), Python 3.11 or newer, Node.js, CMake and a C++ compiler (Visual Studio's build tools on Windows, Xcode's on a Mac). Linux also needs the packages listed in [build.yml](.github/workflows/build.yml).

```sh
python scripts/model.py              # downloads the speech model once, 335 MB
cd src-tauri
cargo test
npx @tauri-apps/cli@2.13.1 build     # the installer is then in target/release/bundle
```

An installer can only be built on the system it is for. On GitHub, [build.yml](.github/workflows/build.yml) builds all of them, and pushing a tag like `v0.1.0` collects them in a draft release, under the names that the download pages link to.

| Where | What |
| --- | --- |
| `src-tauri/src/conductor.rs` | Runs each dictation from the key press to the typed text. Start reading here |
| `src-tauri/src/keys.rs`, `taps.rs` | The key: holding, tapping, double-tapping |
| `src-tauri/src/microphone.rs`, `voice.rs` | Listening, and cutting long dictations at a pause |
| `src-tauri/src/engine.rs`, `words.rs` | The speech model, and tidying up what it heard |
| `src-tauri/src/typist/` | Typing into other programs, one file per system |
| `ui/` | The window and the strip, in plain HTML, CSS and JavaScript. [DESIGN.md](DESIGN.md) explains the look |

After changing a dependency, run `python scripts/licenses.py` to renew the notices that ship with the app.

## Thanks

[SayPill](https://github.com/universal-everything/saypill) and [Handy](https://github.com/cjpais/Handy) showed how good this can be. None of their code is in here, but Phonaut stands on the libraries that the Handy project publishes: [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp), [handy-keys](https://github.com/handy-computer/handy-keys) and [handy-recorder](https://github.com/handy-computer/handy-recorder). The speech model is [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano). The window is made with [Tauri](https://tauri.app).

The name comes from the phonautograph of 1857, the first machine that wrote down a voice. It drew it as a line in soot, which is where the look comes from.

## License

Phonaut's own code is under the [MIT license](LICENSE). The libraries, fonts and speech model that ship with it keep their own, listed in [licenses.txt](src-tauri/licenses.txt).
