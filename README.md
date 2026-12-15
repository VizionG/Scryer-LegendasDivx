# LegendasDivx for Scryer

A third-party Scryer subtitle-provider plugin for [LegendasDivx.pt](https://www.legendasdivx.pt/).

**Status: initial implementation — build and live-site behaviour still need verification.** The provider uses the site's phpBB login and the search/download routes documented by the existing Bazarr LegendasDivx provider. Site markup, account restrictions, anti-bot challenges and rate limits can change independently.

## Features

- Authentication using a manually supplied LegendasDivx session cookie.
- Movie searches by IMDb ID when available, otherwise by title.
- Episode searches using series IMDb ID, season and episode; title-based fallback is used when no series IMDb ID is available.
- Portuguese (Portugal) and Portuguese (Brazil) language filters.
- Subtitle metadata: uploader, description/release information, hit count and FPS where the site exposes them.
- Subtitle download, returning the original file/archive to Scryer.

## Authentication

Configure **LegendasDivx session cookie** in the provider settings in Scryer. In a browser where you are logged in to LegendasDivx, open Developer Tools → Network, select a request to `www.legendasdivx.pt`, and copy the value of its `Cookie` request header (the value only, without the `Cookie:` prefix). Paste the complete value into the provider setting.

Treat this cookie like your password: anyone who obtains it may be able to use your LegendasDivx account. Do not commit it, put it in Docker Compose, or share it in logs or issue reports. Session cookies expire; when that happens, copy a fresh cookie from your browser and update the setting.

The plugin sends the supplied cookie with search and download requests. It does not perform a username/password login or refresh the session automatically.

## Build

The plugin is a WASI Preview 2 component using Scryer's subtitle-provider world (`scryer:subtitle/subtitle-provider@1.1.0`).

Requirements: a current Rust toolchain with the `wasm32-wasip2` target.

```sh
rustup target add wasm32-wasip2
cargo build --profile plugin-release --target wasm32-wasip2
```

The artifact is:

```text
target/wasm32-wasip2/plugin-release/legendasdivx_subtitle_provider.wasm
```

A GitHub Actions workflow builds the component on pushes and tags. Tagged builds attach the WASM artifact to a GitHub Release.

## Installation

This repository is the source and build pipeline. Install the compiled WASM component using the plugin installation method supported by your Scryer version. A GitHub source URL alone is not a compiled plugin artifact.

## Privacy and limitations

- Credentials are sent only to `www.legendasdivx.pt` over HTTPS.
- The provider does not bypass CAPTCHA, IP blocks, account restrictions or the site's daily search limits.
- It does not claim FPS compatibility scoring; FPS is shown as release information only.
- It does not unpack downloaded archives itself; Scryer's normal archive handling is expected to process them.
- This project is independent and is not affiliated with LegendasDivx or Scryer.
