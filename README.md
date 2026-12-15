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

The plugin needs the **complete Cookie request-header value** from a browser session that is already logged in to LegendasDivx. Do not copy a `Set-Cookie` response header, and do not include the literal `Cookie:` label.

### Before you start

1. Open [LegendasDivx](https://www.legendasdivx.pt/) and sign in normally.
2. Keep that tab open. The browser must remain logged in while you collect the cookie.
3. Open Developer Tools with `F12` (or `Ctrl+Shift+I` on Windows/Linux).
4. Select the **Network** panel.
5. Reload the LegendasDivx page. The Network panel should now show requests.
6. Select a request whose host is `www.legendasdivx.pt` (for example, the main page request).
7. In the request details, open **Headers** and find **Request Headers**. Locate the header named **Cookie**.
8. Copy the complete value of that request header. It should be a single line containing one or more `name=value` pairs separated by semicolons. Do not copy the `Cookie:` name, surrounding quotes, or any `Set-Cookie` values.

If the selected request does not show a Cookie request header, choose another request to `www.legendasdivx.pt` made after login. Make sure you are looking under **Request Headers**, not **Response Headers**.

### Firefox

1. Press `F12` and choose **Network** (or open it with `Ctrl+Shift+E`).
2. Reload the logged-in LegendasDivx tab.
3. Click a request to `www.legendasdivx.pt` in the request list.
4. In the right-hand pane, open **Headers**.
5. Under **Request Headers**, find **Cookie**.
6. Right-click the Cookie header/value and choose **Copy Value** if available. Otherwise, select and copy the entire value after `Cookie:`.

### Google Chrome

1. Press `F12` (or `Ctrl+Shift+I`) and choose **Network**.
2. Reload the logged-in LegendasDivx tab.
3. Click a request to `www.legendasdivx.pt` in the request list.
4. In the request details, open **Headers**.
5. Expand **Request Headers** if necessary and find **Cookie**.
6. Right-click the Cookie header/value and choose **Copy value** if available. Otherwise, select and copy the entire value after `Cookie:`.

### Add the cookie to Scryer

1. Open Scryer and go to the LegendasDivx provider's configuration/settings.
2. Paste the copied value into **LegendasDivx session cookie**.
3. Save the setting and run a subtitle search.

The value should look structurally similar to this (these are fake example values, not usable credentials):

```text
phpbb3_example_u=12345; phpbb3_example_k=EXAMPLE_TOKEN; phpbb3_example_sid=EXAMPLE_SESSION
```

Copy all cookie pairs shown by the browser, not just one of them. The exact cookie names may differ.

### Security and session expiry

Treat this cookie like your password: anyone who obtains it may be able to use your LegendasDivx account. Do not paste it into chat, screenshots, issue reports, source files, Git commits, Docker Compose files, or logs. Avoid sharing browser screenshots while Developer Tools is showing request headers.

The cookie is a bearer credential. If you think it has been exposed, sign out of LegendasDivx (and sign back in if needed) to invalidate the session where supported. Session cookies expire; when that happens, repeat the steps above and replace the value in Scryer.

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
