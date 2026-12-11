# Crystoleum

Screen recorder and instant replay for Windows. Records the screen or a single game, keeps the
last few minutes in a buffer you can save with one key, and has a built-in player for trimming
and sharing clips.

Download: https://crystoleum.app

## Building

Needs Rust, Node.js 24 and the Microsoft C++ build tools.

```
cd app
npm ci
npx tauri build
```

The installer ends up in `target/release/bundle/nsis`.

## Layout

- `crates/engine`: capture, encoding, audio and file writing
- `app/src-tauri`: the desktop app around the engine
- `app/src`: the interface (SvelteKit)

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

The installer includes [FFmpeg](https://ffmpeg.org), a GPL build from [gyan.dev](https://www.gyan.dev/ffmpeg/builds/), unchanged.
