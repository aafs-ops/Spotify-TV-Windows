# Spotify TV for Windows

Spotify's own TV interface as a small Rust app, made for a controller and a couch.
A port of [Spotify-TV-Linux](https://github.com/SteamDeckConsoleAPPS/Spotify-TV-Linux) that replaces
bundled Electron with the WebView2 runtime already in Windows 11.

- Sharp at any window size, with an on-screen keyboard and live search
- DualSense, DualShock 4 and Xbox controllers over USB or Bluetooth, with haptic feedback
- A 0.6 MB exe; nothing else to install on Windows 11

Unofficial, and not affiliated with Spotify. You need a Spotify account.

## Run

You need [Rust](https://rustup.rs) to build it.

```
cargo build --release
target\release\spotify-tv.exe
```

It starts fullscreen; add `--windowed` for a window. The exe is self-contained, so you can copy it
anywhere and pin it. Sign in with the code shown on screen. The session is kept in
`%LOCALAPPDATA%\SpotifyTV`; delete that folder to sign out completely.

## Controls

| DualSense / DualShock 4 | Xbox | Keyboard | Action |
| --- | --- | --- | --- |
| D-pad, left stick | D-pad, left stick | Arrows | Move |
| Cross | A | Enter | Select |
| Circle | B | Esc | Back; on Home, offers to close the app |
| Square, Options | X, Menu | Space | Play / pause |
| L1 / R1 | LB / RB | Page Down / Page Up | Previous / next |
| L2 / R2 | LT / RT | | Rewind / fast forward |
| | | F11 | Fullscreen |

Selecting a text box, such as Search, opens an on-screen keyboard with the letters of your Windows
keyboard layout. Results appear while you type.

| DualSense / DualShock 4 | Xbox | On-screen keyboard |
| --- | --- | --- |
| Square (hold to repeat) | X | Delete |
| Triangle | Y | Space |
| L1 / R1 | LB / RB | Move the cursor |
| L2 | LT | Shift |
| R2, Circle | RT, B | Finish |

A real keyboard works too: with the search box highlighted, just type. Enter finishes.

USB and Bluetooth both work, and controllers can be connected at any time. They are only read while
the app is in the foreground, so it never reacts while you play a game. The controller ticks when
focus moves, when you press a button, and when you reach an edge.

A DualShock 4 on Bluetooth switches to its extended mode at the first rumble. A game that only knows
the basic mode may need the controller reconnected afterwards.

## Code

- `src/main.rs`: window, WebView2 host, navigation rules
- `src/input.rs`: controllers to TV remote keys, and rumble
- `src/shim.js`: runs in the page: keys, feedback, sharp artwork
- `src/keyboard.js`, `src/keyboard.css`: on-screen keyboard
- `src/motion.css`: focus and page animation
- `src/offline.html`: shown when Spotify cannot be reached

`cargo test` runs the checks. With a Sony controller connected and left alone,
`cargo test real_pad -- --ignored` tests the hardware; it should rumble three times.

MIT licensed, see `LICENSE`. Independent project; Spotify's interface, service and name belong to Spotify AB.
