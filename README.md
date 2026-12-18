Simple on-screen protractor / compass written in [Rust](https://www.rust-lang.org). It draws its window itself, with [resvg](https://github.com/linebender/resvg), and shows it with [egui](https://github.com/emilk/egui) on linux and mac, and as a layered window on windows. It is meant to sit on top of maps, to determine headings from lines of sight. The dial can be turned to line up with maps that aren't oriented North. The window is transparent and stays above other windows (on Wayland, this [takes an extra step](#staying-on-top-on-wayland)).

![Screenshot](screenshot.png)

Put the center of the dial on your position and point the mouse at a target. The red line follows the mouse, and the box near the center shows the heading in degrees.

| Input           | Action                                       |
| --------------- | -------------------------------------------- |
| s or left click | Freeze / unfreeze the heading line           |
| Right drag      | Turn the dial                                |
| n               | Turn the dial back to north-up               |
| Minus (-)       | Decrease dial opacity (hold to keep going)   |
| Equal (=)       | Increase dial opacity (hold to keep going)   |
| Zero (0)        | Reset dial opacity to 50%                    |
| d               | Toggle window decorations / titlebar         |
| Escape or q     | Exit the program                             |

To read headings off a map that isn't north-up, drag the dial with the right mouse button until its north lines up with the map's. The box then shows the heading on the turned dial. While you turn it, the heading line hides, unless it is frozen: then it stays put and the box follows the dial.

The line of text along the bottom of the window lists the keys, and fades with the dial. The minus, plus and zero keys on the numeric keypad work too. Drag the titlebar to move the window, and the window borders to resize it.

## Downloading

Ready-made programs for linux (x86_64 and arm64), windows (x86_64) and mac (Intel and Apple Silicon in one file) are on the [releases page](https://github.com/MonkeeSage/protractor-rs/releases). Each is a single file that can be put anywhere and run; there is nothing to install. The licenses file next to them holds the license of the program and of the fonts built into it. They are built from the tagged source by a GitHub Actions workflow, [`release.yml`](.github/workflows/release.yml), which also lists their SHA-256 checksums in `SHA256SUMS`.

The programs aren't signed, so the first run takes an extra step:

- **Linux:** make the file executable, then run it. It needs glibc 2.28 or later and OpenGL.

  ```shell
  chmod +x protractor-*-linux-*
  ./protractor-*-linux-*
  ```

- **Windows:** if SmartScreen says "Windows protected your PC", click "More info", then "Run anyway".

- **Mac:** make the file executable and clear the quarantine flag that downloads get, or macOS will refuse to open it:

  ```shell
  chmod +x protractor-*-macos-universal
  xattr -d com.apple.quarantine protractor-*-macos-universal
  ```

  Instead of `xattr`, you can try to open it once, then allow it under System Settings > Privacy & Security.

## Building

Install Rust 1.95 or later, then:

```shell
git clone https://github.com/MonkeeSage/protractor-rs
cd protractor-rs
cargo build --release
```

The program will be `target/release/protractor` on linux and mac, and `target\release\protractor.exe` on windows. It is a single file that can be copied anywhere. `cargo install --path .` puts it in `~/.cargo/bin` instead.

On linux, it runs natively on Wayland, and uses X11 when there is no Wayland session. It needs OpenGL. So far it has only been tested on linux, apart from a quick try of the windows version in Wine. The mac version has not been tried.

On windows, a window drawn through the GPU comes out black instead of transparent with some graphics drivers ([egui#4451](https://github.com/emilk/egui/issues/4451)), so there the program makes a layered window instead, which windows composites without the graphics driver. Windows draws no titlebar for such a window, so the program draws its own.

### Cross-compiling

If you set `RUSTFLAGS` to something like `-Ctarget-cpu=native`, clear it first, as it also applies to other platforms: `export RUSTFLAGS=`.

For windows, install MinGW-w64, then:

```shell
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

For linux on another architecture, or with an older glibc than yours (2.28 here), install [zig](https://ziglang.org) and [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), then:

```shell
rustup target add aarch64-unknown-linux-gnu
cargo zigbuild --release --target aarch64-unknown-linux-gnu.2.28
```

Building for mac from another platform also takes a copy of Apple's SDK. See the cargo-zigbuild documentation.

## Staying on top on Wayland

Wayland has no way for a program to ask to stay above other windows, so you have to tell the desktop instead. On KDE, right-click the titlebar and choose More Actions > Keep Above Others. To make that permanent, add a window rule in System Settings with the window class `protractor` and the property "Keep above other windows" set to Force, Yes.

Or run it through XWayland, where it stays on top by itself:

```shell
WAYLAND_DISPLAY= protractor
```

## Changing the dial

The dial is an SVG image, `dial.svg`, that is embedded in the program. It is generated by `examples/gendial.rs`. To change the design, edit that program and run:

```shell
cargo run --example gendial
cargo build --release
```

The lettering uses the [Go fonts](https://go.dev/blog/go-fonts). Their license is in `fonts/README`.

## License

MIT, see `LICENSE`. The fonts in `fonts/` have their own license, in `fonts/README`.
