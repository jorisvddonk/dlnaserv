# dlnaserv

A small, single-binary DLNA/UPnP media server written in Rust. Point it at a
directory and it exposes that directory on the LAN so DLNA-capable video
players (VLC, Infuse, TVs, consoles, etc.) can browse and stream the files.

There is **no transcoding and no thumbnail generation**. Files are served as-is
over HTTP with byte-range support, which is what most players need for seeking.

## Build

```sh
cargo build --release
# binary: target/release/dlnaserv
```

## Prebuilt binaries

Each release on the [releases page](https://github.com/jorisvddonk/dlnaserv/releases)
ships self-contained binaries named after their Rust target triple:

- `dlnaserv-<version>-aarch64-apple-darwin` — macOS on Apple Silicon
- `dlnaserv-<version>-x86_64-unknown-linux-musl` — Linux x86-64, statically linked
- `dlnaserv-<version>-x86_64-pc-windows-gnu.exe` — Windows x86-64

On macOS and Linux, `chmod +x` the downloaded file before running it. The Linux
build is fully static and the Windows build needs no extra runtime DLLs.

## Usage

```sh
./target/release/dlnaserv ~/Videos
```

Options:

```
Usage: dlnaserv [OPTIONS] <DIR>

Arguments:
  <DIR>  Directory to share

Options:
  -n, --name <NAME>                Friendly name shown in DLNA clients [default: dlnaserv]
  -p, --port <PORT>                HTTP port for descriptions and media [default: 8200]
      --bind <BIND>                Address to bind the HTTP server to [default: 0.0.0.0]
      --host <HOST>                Host/IP advertised to clients (defaults to the LAN address)
      --subs-count [<SUBS_COUNT>]  Append "(+N subs)" to titles that have sidecar subtitles [default: true]
  -h, --help                       Print help
  -V, --version                    Print version
```

Example with a custom name and port:

```sh
./target/release/dlnaserv --name "Living Room Movies" --port 8200 ~/Videos
```

At startup it prints the URL and device UUID. Open that URL in a browser to see
the UPnP device description and verify the server is reachable.

## How discovery works

- **SSDP**: listens on `239.255.255.250:1900`, answers `M-SEARCH` requests, and
  sends periodic `ssdp:alive` announcements (plus `ssdp:byebye` on Ctrl+C).
- **Device description**: `GET /rootDesc.xml`
- **ContentDirectory**: browse actions over SOAP at `/ContentDirectory/control`
- **ConnectionManager**: protocol info at `/ConnectionManager/control`
- **Media**: `GET /media/<relative-path>` with `Range` request support

The shared directory is browsed live, so files added while the server is running
show up on the next browse. The device UUID is derived from the friendly name and
directory path, so it stays stable across restarts.

## Client notes

- Most clients find the server automatically once it is on the same LAN.
- If a player can't see it, check the macOS/Windows firewall and allow incoming
  connections for the binary. Ensure UDP port 1900 and the chosen TCP port are
  reachable.
- For multi-homed machines, use `--host` to advertise the address of the
  interface you want clients to use.
- **External subtitles**: a sidecar `.srt`/`.vtt`/`.sub` whose name matches a
  video (same stem, optionally followed by language/flag tags such as `.en`,
  `.eng`, `.fr`, `.sdh`, `.forced` — including several, e.g. `.en.forced`) is
  attached to that video item and hidden from the file listing. Attached items
  show a `(+N subs)` suffix in their title by default; disable it with
  `--subs-count=false`. A subtitle file that does not match any video is left
  visible as a plain item rather than disappearing. Because DLNA has no standard
  subtitle mechanism, the server emits several de-facto dialects at once and lets
  the client pick:
  - an extra `<res protocolInfo="http-get:*:text/srt:*">` (Kodi, 8player, …)
  - Samsung `sec:CaptionInfoEx` / `sec:CaptionInfo` hints
  - Panasonic `pv:subtitleFileUri` / `pv:subtitleFileType` attributes on the video `<res>`
  - the `CaptionInfo.sec` / `getCaptionInfo.sec` response headers on video requests (Samsung HEAD lookup)

  Support is still entirely client-dependent: a player that implements none of
  these will not show the subtitles.

## Development

```sh
cargo test
cargo clippy --all-targets
```

## License

MIT-0 (MIT No Attribution). See [LICENSE](LICENSE).
