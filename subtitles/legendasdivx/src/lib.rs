//! LegendasDivx.pt subtitle provider for Scryer (WASI Preview 2).
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use scraper::{Element, Html, Selector};
use scryer_plugin_pdk::sdk::{
    ConfigFieldDef, ConfigFieldType, ConfigFieldValueSource, PluginDescriptor, PluginErrorCode,
    PluginResult, ProviderDescriptor, SDK_VERSION, SubtitleCapabilities, SubtitleDescriptor,
    SubtitleMatchHint, SubtitleMatchHintKind, SubtitlePluginCandidate, SubtitlePluginDownloadRequest,
    SubtitlePluginDownloadResponse, SubtitlePluginSearchRequest, SubtitlePluginSearchResponse,
    SubtitlePluginValidateConfigResponse, SubtitleProviderMode, SubtitleQueryMediaKind,
    SubtitleValidateConfigStatus, current_sdk_constraint,
};
use scryer_plugin_pdk::{HttpRequest, PluginHttpRequest, PluginSubtitleCommand, PluginSubtitleCommandResult, config, http, plugin_error, runtime};
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use url::form_urlencoded;

wit_bindgen::generate!({
    world: "scryer:subtitle/subtitle-provider@1.1.0",
    path: ["../../pdk/scryer-plugin-pdk/wit/host-v1.0.0", "../../pdk/scryer-plugin-pdk/wit/runtime-v1.0.0", "../../pdk/scryer-plugin-pdk/wit/subtitle-v1.1.0"],
    generate_all,
});

scryer_plugin_pdk::scryer_subtitle_component_main!(
    descriptor = descriptor,
    handler = handle_command,
);

const BASE: &str = "https://www.legendasdivx.pt";
const LOGIN: &str = "https://www.legendasdivx.pt/forum/ucp.php?mode=login";
const SEARCH: &str = "https://www.legendasdivx.pt/modules.php";
const UA: &str = "Mozilla/5.0";

#[derive(Serialize, Deserialize)]
struct DownloadRef {
    url: String,
    filename: String,
}

fn descriptor() -> PluginDescriptor {
    PluginDescriptor {
        id: "legendasdivx".into(),
        name: "LegendasDivx".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        sdk_version: SDK_VERSION.into(),
        sdk_constraint: current_sdk_constraint(),
        socket_permissions: vec![],
        settings: vec![],
        provider: ProviderDescriptor::Subtitle(SubtitleDescriptor {
            provider_type: "legendasdivx".into(),
            provider_aliases: vec!["legendasdivx.pt".into()],
            default_base_url: Some(BASE.into()),
            allowed_hosts: vec!["www.legendasdivx.pt".into()],
            capabilities: SubtitleCapabilities {
                mode: SubtitleProviderMode::Catalog,
                supported_media_kinds: vec![SubtitleQueryMediaKind::Movie, SubtitleQueryMediaKind::Episode],
                supports_hash_lookup: false,
                supports_forced: false,
                supports_hearing_impaired: false,
                supports_ai_translated: false,
                supports_machine_translated: false,
                supported_languages: vec!["por".into(), "pob".into()],
                ..Default::default()
            },
            config_fields: vec![
                ConfigFieldDef {
                    key: "username".into(),
                    label: "LegendasDivx username".into(),
                    field_type: ConfigFieldType::String,
                    required: true,
                    default_value: None,
                    value_source: ConfigFieldValueSource::User,
                    role: None,
                    host_binding: None,
                    options: vec![],
                    help_text: Some("Your LegendasDivx account username.".into()),
                    ..Default::default()
                },
                ConfigFieldDef {
                    key: "password".into(),
                    label: "LegendasDivx password".into(),
                    field_type: ConfigFieldType::Password,
                    required: true,
                    default_value: None,
                    value_source: ConfigFieldValueSource::User,
                    role: None,
                    host_binding: None,
                    options: vec![],
                    help_text: Some("Your LegendasDivx account password.".into()),
                    ..Default::default()
                },
            ],
        }),
    }
}

async fn handle_command(command: PluginSubtitleCommand) -> PluginSubtitleCommandResult {
    match command {
        PluginSubtitleCommand::ValidateConfig(_) => PluginSubtitleCommandResult::ValidateConfig(
            PluginResult::Ok(validate_config().await),
        ),
        PluginSubtitleCommand::Search(request) => PluginSubtitleCommandResult::Search(search(&request).await),
        PluginSubtitleCommand::Download(request) => PluginSubtitleCommandResult::Download(download(&request).await),
        PluginSubtitleCommand::Generate(_) => PluginSubtitleCommandResult::Generate(PluginResult::Err(
            plugin_error(PluginErrorCode::Unsupported, "LegendasDivx is a catalog provider and cannot generate subtitles").build()
        )),
        PluginSubtitleCommand::Sync(_) => PluginSubtitleCommandResult::Sync(PluginResult::Err(
            plugin_error(PluginErrorCode::Unsupported, "LegendasDivx cannot synchronize subtitles").build()
        )),
    }
}

fn credentials() -> Result<(String, String), scryer_plugin_pdk::PluginError> {
    let username = config::get("username").ok().flatten().unwrap_or_default();
    let password = config::get("password").ok().flatten().unwrap_or_default();
    if username.trim().is_empty() || password.is_empty() {
        return Err(plugin_error(PluginErrorCode::InvalidConfig, "LegendasDivx username and password are required").build());
    }
    Ok((username, password))
}

async fn validate_config() -> SubtitlePluginValidateConfigResponse {
    match login().await {
        Ok(_) => SubtitlePluginValidateConfigResponse {
            status: SubtitleValidateConfigStatus::Valid,
            message: None,
            retry_after_seconds: None,
        },
        Err(error) => SubtitlePluginValidateConfigResponse {
            status: if error.code == PluginErrorCode::AuthFailed {
                SubtitleValidateConfigStatus::AuthFailed
            } else if error.code == PluginErrorCode::InvalidConfig {
                SubtitleValidateConfigStatus::InvalidConfig
            } else {
                SubtitleValidateConfigStatus::Unreachable
            },
            message: Some(error.public_message),
            retry_after_seconds: error.retry_after_seconds,
        },
    }
}

/// One HTTP response with every header field preserved. `http::request` folds
/// the headers into a map that keeps a single value per name, which drops all
/// but one `Set-Cookie` — phpBB sets several (`_u`, `_k`, `_sid`) on login.
struct Fetched {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    redirect_trace: String,
}

async fn fetch_fields(
    method: &str,
    url: &str,
    cookies: &str,
    extra: &[(&str, &str)],
    body: Vec<u8>,
) -> Result<Fetched, scryer_plugin_pdk::PluginError> {
    let mut headers = BTreeMap::new();
    // Match the exact session-wide headers used by Bazarr's RetryingCFSession.
    headers.insert("User-Agent".to_string(), UA.to_string());
    headers.insert("Accept".to_string(), "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8".to_string());
    headers.insert("Origin".to_string(), BASE.to_string());
    headers.insert("Referer".to_string(), BASE.to_string());
    for (key, value) in extra {
        headers.insert((*key).to_string(), (*value).to_string());
    }
    if !cookies.is_empty() {
        headers.insert("Cookie".to_string(), cookies.to_string());
    }
    let response = runtime::http_fields(PluginHttpRequest {
        url: url.to_string(),
        method: Some(method.to_string()),
        headers,
        body,
    })
    .await
    .map_err(|e| plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx {method} request failed: {e}")).build())?;
    Ok(Fetched { status: response.status, headers: response.headers, body: response.body, redirect_trace: String::new() })
}

/// Split a `Set-Cookie` field value that a host may have folded with ", ".
/// A comma inside `Expires=Wed, 21-Dec-2026 ...` is not a separator: such a
/// continuation has no `=` before its first `;`.
fn split_set_cookie(value: &str) -> Vec<String> {
    let mut cookies: Vec<String> = Vec::new();
    for piece in value.split(',') {
        let head = piece.split(';').next().unwrap_or("");
        if head.contains('=') || cookies.is_empty() {
            cookies.push(piece.trim().to_string());
        } else if let Some(last) = cookies.last_mut() {
            last.push(',');
            last.push_str(piece);
        }
    }
    cookies
}

fn apply_set_cookies(jar: &mut Vec<(String, String)>, headers: &[(String, String)]) {
    for (field, value) in headers {
        if !field.eq_ignore_ascii_case("set-cookie") { continue; }
        for raw in split_set_cookie(value) {
            let mut parts = raw.split(';');
            let Some((name, val)) = parts.next().and_then(|pair| pair.split_once('=')) else { continue; };
            let (name, val) = (name.trim().to_string(), val.trim().to_string());
            if name.is_empty() { continue; }
            let expired = val.eq_ignore_ascii_case("deleted")
                || parts.any(|attr| attr.trim().eq_ignore_ascii_case("max-age=0"));
            jar.retain(|(existing, _)| *existing != name);
            if !expired { jar.push((name, val)); }
        }
    }
}

fn cookie_header(jar: &[(String, String)]) -> String {
    jar.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
}

/// A logged-in phpBB session has a `phpbb*_u` cookie holding the user id;
/// user id 1 is the anonymous/guest account.
fn is_logged_in(jar: &[(String, String)]) -> bool {
    jar.iter().any(|(name, value)| {
        let name = name.to_ascii_lowercase();
        name.starts_with("phpbb") && name.ends_with("_u") && !value.is_empty() && value != "1"
    })
}

/// Find the form that actually contains the password field (the first `<form>`
/// on a phpBB page is usually the search box) and collect its fields.
fn login_form(html: &str, username: &str, password: &str) -> Option<(String, Vec<(String, String)>)> {
    let document = Html::parse_document(html);
    let forms = Selector::parse("form").ok()?;
    let inputs = Selector::parse("input[name]").ok()?;
    let password_input = Selector::parse("input[name=\"password\"]").ok()?;
    let form = document.select(&forms).find(|form| form.select(&password_input).next().is_some())?;
    let action = form.value().attr("action").unwrap_or(LOGIN);
    let action = url::Url::parse(LOGIN).ok()?.join(action).ok()?.to_string();
    // Match Bazarr's form handling: collect every named input and its
    // value, then override username/password. Do not silently discard
    // phpBB fields based on input type or checked state.
    let mut fields: Vec<(String, String)> = Vec::new();
    for input in form.select(&inputs) {
        let name = input.value().attr("name").unwrap_or("");
        if name.is_empty() { continue; }
        let value = input.value().attr("value").unwrap_or("");
        set_form_value(&mut fields, name, value);
    }
    set_form_value(&mut fields, "username", username);
    set_form_value(&mut fields, "password", password);
    Some((action, fields))
}

/// Follow the redirects that requests.Session follows automatically in Bazarr.
/// Scryer's runtime HTTP capability performs exactly one request, so the plugin
/// must carry Set-Cookie values forward and follow phpBB's redirect itself.
async fn fetch_follow_redirects(
    method: &str,
    url: &str,
    jar: &mut Vec<(String, String)>,
    extra: &[(&str, &str)],
    body: Vec<u8>,
) -> Result<Fetched, scryer_plugin_pdk::PluginError> {
    let mut current_url = url.to_string();
    let mut current_method = method.to_string();
    let mut current_body = body;
    let mut trace: Vec<String> = Vec::new();

    for redirect_number in 0..=8 {
        let request_headers = if redirect_number == 0 {
            extra.to_vec()
        } else {
            vec![("Accept", "text/html"), ("Referer", current_url.as_str())]
        };
        let response = fetch_fields(
            &current_method,
            &current_url,
            &cookie_header(jar),
            &request_headers,
            current_body.clone(),
        ).await?;

        // Process cookies before following Location: phpBB may authenticate the
        // session on the redirect response itself.
        apply_set_cookies(jar, &response.headers);

        let location = response.headers.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("location"))
            .map(|(_, value)| value.trim().to_string());
        let current_path = url::Url::parse(&current_url).map(|u| format!("{}{}", u.path(), u.query().map(|q| format!("?{q}")).unwrap_or_default())).unwrap_or_else(|_| "(invalid-url)".into());
        trace.push(format!("{} {}", response.status, current_path));
        if let Some(target) = location.as_deref() {
            let target_path = url::Url::parse(&current_url).ok()
                .and_then(|base| base.join(target).ok())
                .map(|u| u.path().to_string()).unwrap_or_else(|| "(invalid-location)".into());
            trace.push(format!("Location {}", target_path));
        }
        let is_redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308);
        if !is_redirect || location.as_deref().unwrap_or("").is_empty() {
            return Ok(Fetched { redirect_trace: trace.join(" -> "), ..response });
        }
        if redirect_number == 8 {
            return Err(plugin_error(
                PluginErrorCode::UpstreamUnavailable,
                "LegendasDivx returned too many redirects while logging in.",
            ).build());
        }

        let next_url = url::Url::parse(&current_url)
            .and_then(|base| base.join(location.as_deref().unwrap()))
            .map_err(|_| plugin_error(
                PluginErrorCode::UpstreamUnavailable,
                "LegendasDivx returned an invalid login redirect.",
            ).build())?;
        if next_url.scheme() != "https" || next_url.host_str() != Some("www.legendasdivx.pt") {
            return Err(plugin_error(
                PluginErrorCode::UpstreamUnavailable,
                "LegendasDivx redirected outside its permitted HTTPS host.",
            ).build());
        }

        // Match common browser/requests behaviour: 303 always becomes GET;
        // 301/302 convert POST to GET; 307/308 preserve method and body.
        if response.status == 303
            || (matches!(response.status, 301 | 302) && current_method == "POST")
        {
            current_method = "GET".to_string();
            current_body.clear();
        }
        current_url = next_url.to_string();
    }

    Err(plugin_error(
        PluginErrorCode::UpstreamUnavailable,
        "LegendasDivx login redirect handling failed.",
    ).build())
}

async fn login() -> Result<String, scryer_plugin_pdk::PluginError> {
    let (username, password) = credentials()?;
    let mut jar: Vec<(String, String)> = Vec::new();
    // Bazarr deliberately spaces both login requests by one second.
    runtime::sleep(1000).await;
    let first = fetch_follow_redirects(
        "GET",
        LOGIN,
        &mut jar,
        &[],
        Vec::new(),
    ).await?;
    if first.status >= 400 {
        return Err(plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx login page returned HTTP {}", first.status)).build());
    }
    let html = String::from_utf8_lossy(&first.body).to_string();
    let Some((form_action, form)) = login_form(&html, &username, &password) else {
        return Err(plugin_error(PluginErrorCode::UpstreamUnavailable, "LegendasDivx login form not found (the site may be showing a bot-protection page).").build());
    };
    // phpBB rejects a form token that is submitted too quickly after it was issued.
    runtime::sleep(1000).await;
    let body = encode_form(&form).into_bytes();
    // Match Bazarr's proven provider: post to the canonical login endpoint
    // and use the site root as Referer, while retaining hidden form fields.
    let response = fetch_follow_redirects(
        "POST",
        &form_action,
        &mut jar,
        &[
            ("Origin", BASE),
            ("Referer", BASE),
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8"),
        ],
        body,
    ).await?;
    if response.status >= 500 || response.status == 403 || response.status == 429 {
        return Err(plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx login returned HTTP {}", response.status)).build());
    }
    if !is_logged_in(&jar) {
        let page = String::from_utf8_lossy(&response.body).to_lowercase();
        let post_cookie_names = response.headers.iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .flat_map(|(_, value)| split_set_cookie(value))
            .filter_map(|raw| raw.split(';').next()?.split_once('=').map(|(name, _)| name.trim().to_string()))
            .collect::<Vec<_>>().join(",");
        let response_forms = {
            let document = Html::parse_document(&page);
            let forms = Selector::parse("form").unwrap();
            let inputs = Selector::parse("input[name],button[name]").unwrap();
            document.select(&forms).map(|form| {
                let action = form.value().attr("action").unwrap_or("(no-action)");
                let names = form.select(&inputs).filter_map(|input| input.value().attr("name"))
                    .collect::<Vec<_>>().join(",");
                format!("{}({})", action, names)
            }).take(4).collect::<Vec<_>>().join(" | ")
        };
        let message = if page.contains("confirm_code") || page.contains("g-recaptcha") || page.contains("h-captcha") {
            "LegendasDivx requires a CAPTCHA to log in (usually after failed attempts). Log in once in a browser, then retry."
        } else if page.contains("form_invalid") {
            "LegendasDivx rejected the login form token. Try again."
        } else {
            let cookie_names = jar.iter()
                .map(|(name, _)| name.as_str())
                .filter(|name| name.starts_with("phpbb"))
                .collect::<Vec<_>>().join(",");
            let title = Html::parse_document(&page)
                .select(&Selector::parse("title").unwrap())
                .next()
                .map(|e| e.text().collect::<String>().trim().to_string())
                .unwrap_or_else(|| "(no title)".to_string());
            return Err(plugin_error(
                PluginErrorCode::AuthFailed,
                format!("LegendasDivx login was not authenticated. HTTP {}; page title: {}; POST target: {}; GET trace: [{}]; POST trace: [{}]; response headers: [{}]; response hints: [{}]; response body bytes: {}; response forms: [{}]; phpBB cookies after GET: [{}]; Set-Cookie names after POST: [{}]; submitted fields: [{}].", response.status, title, form_action, first.redirect_trace, response.redirect_trace, response.headers.iter().map(|(n, _)| n.to_ascii_lowercase()).collect::<Vec<_>>().join(","), { let body = String::from_utf8_lossy(&response.body).to_ascii_lowercase(); [("cloudflare_challenge", body.contains("cf-chl-") || body.contains("challenge-platform")), ("captcha", body.contains("captcha")), ("login_error", body.contains("login_error") || body.contains("form_invalid") || body.contains("incorrect_password") || body.contains("invalid_username")), ("login_form", body.contains("mode=login") || body.contains(r#"name="password""#))].iter().filter(|(_, found)| *found).map(|(name, _)| *name).collect::<Vec<_>>().join(",") }, response.body.len(), response_forms, cookie_names, post_cookie_names, form.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(",")),
            ).build());
        };
        return Err(plugin_error(PluginErrorCode::AuthFailed, message).build());
    }
    Ok(cookie_header(&jar))
}

async fn search(request: &SubtitlePluginSearchRequest) -> PluginResult<SubtitlePluginSearchResponse> {
    let cookies = match login().await {
        Ok(value) => value,
        Err(error) => return PluginResult::Err(error),
    };
    let languages = requested_languages(&request.languages);
    if languages.is_empty() {
        return PluginResult::Ok(SubtitlePluginSearchResponse { results: vec![] });
    }
    let mut candidates = Vec::new();
    for (language, _category) in languages {
        let url = search_url(request, language);
        match fetch_search_pages(&url, &cookies, request, language) {
            Ok(mut found) => candidates.append(&mut found),
            Err(error) => return PluginResult::Err(error),
        }
    }
    PluginResult::Ok(SubtitlePluginSearchResponse { results: candidates })
}

fn requested_languages(requested: &[String]) -> Vec<(&'static str, &'static str)> {
    let mut result = Vec::new();
    for language in requested {
        let value = language.to_ascii_lowercase();
        if value == "por" || value == "pt" || value == "pt-pt" || value == "pt_pt" {
            if !result.iter().any(|(code, _)| *code == "por") { result.push(("por", "28")); }
        } else if value == "pob" || value == "pt-br" || value == "pt_br" {
            if !result.iter().any(|(code, _)| *code == "pob") { result.push(("pob", "29")); }
        }
    }
    result
}

fn search_url(request: &SubtitlePluginSearchRequest, language: &str) -> String {
    let (_, category) = if language == "pob" { ("pob", "29") } else { ("por", "28") };
    let mut params = vec![
        ("name".to_string(), "Downloads".to_string()),
        ("file".to_string(), "jz".to_string()),
        ("d_op".to_string(), "search".to_string()),
        ("op".to_string(), "_jz00".to_string()),
        ("temporada".to_string(), request.season.map(|v| v.to_string()).unwrap_or_default()),
        ("episodio".to_string(), request.episode.map(|v| v.to_string()).unwrap_or_default()),
    ];
    let query;
    if request.media_kind == SubtitleQueryMediaKind::Movie {
        query = request.imdb_id.as_deref().filter(|v| !v.is_empty())
            .or_else(|| request.title_candidates.first().map(String::as_str))
            .unwrap_or(request.title.as_str()).to_string();
        params.push(("query".into(), query));
        params.push(("form_cat".into(), category.into()));
    } else if let Some(imdb) = request.series_imdb_id.as_deref().filter(|v| !v.is_empty()) {
        params.push(("query".into(), "".into()));
        params.push(("faz".into(), "pesquisa_episodio".into()));
        params.push(("imdb".into(), imdb.trim_start_matches("tt").into()));
        params.push(("idioma".into(), category.into()));
    } else {
        let series = request.title_candidates.first().unwrap_or(&request.title);
        params.push(("query".into(), format!("\"{}\" S{:02}E{:02}", series.to_lowercase(), request.season.unwrap_or(0), request.episode.unwrap_or(0))));
        params.push(("form_cat".into(), category.into()));
    }
    let encoded = form_urlencoded::Serializer::new(String::new()).extend_pairs(params).finish();
    format!("{SEARCH}?{encoded}")
}

fn fetch_search_pages(
    url: &str,
    cookies: &str,
    request: &SubtitlePluginSearchRequest,
    language: &str,
) -> Result<Vec<SubtitlePluginCandidate>, scryer_plugin_pdk::PluginError> {
    let mut output = Vec::new();
    for page in 1..=6 {
        let page_url = if page == 1 { url.to_string() } else { format!("{url}&page={page}") };
        let req = HttpRequest::new(&page_url)
            .with_method("GET")
            .with_header("User-Agent", UA)
            .with_header("Accept", "text/html")
            .with_header("Referer", format!("{BASE}/index.php"))
            .with_header("Cookie", cookies);
        let response = http::request::<Vec<u8>>(&req, None)
            .map_err(|e| plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx search failed: {e}")).build())?;
        if response.status_code() == 302 || response.status_code() == 401 {
            return Err(plugin_error(PluginErrorCode::AuthFailed, "LegendasDivx session expired or was redirected to login.").build());
        }
        if response.status_code() == 429 {
            return Err(plugin_error(PluginErrorCode::RateLimited, "LegendasDivx rate limit reached. Try again later.").build());
        }
        if response.status_code() >= 400 {
            return Err(plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx returned HTTP {}", response.status_code())).build());
        }
        let html = String::from_utf8_lossy(&response.body()).to_string();
        if html.to_lowercase().contains("bloqueado") {
            return Err(plugin_error(PluginErrorCode::UpstreamUnavailable, "LegendasDivx reports that this IP is blocked.").build());
        }
        if let Some(count) = search_count(&html) {
            if count >= 145 {
                return Err(plugin_error(PluginErrorCode::RateLimited, "LegendasDivx daily search limit is nearly reached.").build());
            }
        }
        let parsed = parse_results(&html, request, language);
        let empty = parsed.is_empty();
        output.extend(parsed);
        if page == 1 {
            let pages = result_pages(&html);
            if pages <= 1 { break; }
        }
        if empty { break; }
    }
    Ok(output)
}

fn parse_results(html: &str, request: &SubtitlePluginSearchRequest, language: &str) -> Vec<SubtitlePluginCandidate> {
    let document = Html::parse_document(html);
    let boxes = Selector::parse("div.sub_box").unwrap();
    let ths = Selector::parse("th").unwrap();
    let download_sel = Selector::parse("div.sub_footer a.sub_download").unwrap();
    let uploader_sel = Selector::parse("div.sub_header a").unwrap();
    let desc_sel = Selector::parse("td.td_desc.brd_up").unwrap();
    let mut results = Vec::new();
    for item in document.select(&boxes) {
        let mut hits = None;
        let mut fps = None;
        let mut page_language = None;
        for th in item.select(&ths) {
            let label = th.text().collect::<String>().trim().to_string();
            let value = th.next_sibling_element().map(|e| e.text().collect::<String>().trim().to_string()).unwrap_or_default();
            if label == "Hits:" { hits = value.parse::<i64>().ok(); }
            if label == "Frame Rate:" { fps = Some(value); }
            if label == "Idioma:" {
                let img = th.next_sibling_element().and_then(|e| Selector::parse("img").ok().and_then(|s| e.select(&s).next()));
                page_language = img.and_then(|i| i.value().attr("src")).map(str::to_string);
            }
        }
        let language_ok = page_language.as_deref().map(|v| {
            let lower = v.to_ascii_lowercase();
            if language == "por" { lower.contains("portugal") } else { lower.contains("brazil") }
        }).unwrap_or(true);
        if !language_ok { continue; }
        let Some(link) = item.select(&download_sel).next().and_then(|a| a.value().attr("href")) else { continue; };
        let Some(description) = item.select(&desc_sel).next().map(|e| e.text().collect::<String>().trim().to_string()) else { continue; };
        let uploader = item.select(&uploader_sel).next().map(|e| e.text().collect::<String>().trim().to_string()).filter(|s| !s.is_empty());
        let absolute = if link.starts_with("http") { link.to_string() } else { format!("{BASE}/modules.php{link}") };
        let filename = absolute.rsplit('/').next().unwrap_or("subtitle.zip").to_string();
        let provider_file_id = serde_json::to_string(&DownloadRef { url: absolute, filename }).unwrap_or_default();
        if provider_file_id.is_empty() { continue; }
        let mut hints = vec![
            SubtitleMatchHint { kind: SubtitleMatchHintKind::Title, value: None },
            SubtitleMatchHint { kind: SubtitleMatchHintKind::Language, value: Some(language.into()) },
        ];
        if request.media_kind == SubtitleQueryMediaKind::Movie && request.imdb_id.is_some() {
            hints.push(SubtitleMatchHint { kind: SubtitleMatchHintKind::ImdbId, value: None });
        }
        if request.media_kind == SubtitleQueryMediaKind::Episode {
            if request.series_imdb_id.is_some() {
                hints.push(SubtitleMatchHint { kind: SubtitleMatchHintKind::SeriesImdbId, value: None });
            }
            hints.push(SubtitleMatchHint { kind: SubtitleMatchHintKind::SeasonEpisode, value: None });
        }
        if let Some(fps) = fps.as_deref() {
            hints.push(SubtitleMatchHint { kind: SubtitleMatchHintKind::Release, value: Some(format!("FPS {fps}")) });
        }
        results.push(SubtitlePluginCandidate {
            provider_file_id,
            language: language.into(),
            release_info: Some(description),
            hearing_impaired: false,
            forced: false,
            ai_translated: false,
            machine_translated: false,
            uploader,
            download_count: hits,
            match_hints: hints,
        });
    }
    results
}

async fn download(request: &SubtitlePluginDownloadRequest) -> PluginResult<SubtitlePluginDownloadResponse> {
    let cookies = match login().await {
        Ok(value) => value,
        Err(error) => return PluginResult::Err(error),
    };
    let reference: DownloadRef = match serde_json::from_str(&request.provider_file_id) {
        Ok(value) => value,
        Err(_) => return PluginResult::Err(plugin_error(PluginErrorCode::InvalidConfig, "Invalid LegendasDivx download reference").build()),
    };
    let response = match http::request::<Vec<u8>>(
        &HttpRequest::new(&reference.url)
            .with_method("GET")
            .with_header("User-Agent", UA)
            .with_header("Referer", BASE)
            .with_header("Cookie", cookies)
            .with_header("Accept", "*/*"),
        None,
    ) {
        Ok(value) => value,
        Err(error) => return PluginResult::Err(plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx download failed: {error}")).build()),
    };
    if response.status_code() == 429 {
        return PluginResult::Err(plugin_error(PluginErrorCode::RateLimited, "LegendasDivx download rate limit reached").build());
    }
    if response.status_code() >= 400 {
        return PluginResult::Err(plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx download returned HTTP {}", response.status_code())).build());
    }
    let bytes = response.body();
    let filename = response.headers().get("content-disposition")
        .and_then(|v| v.split("filename=").nth(1))
        .map(|v| v.trim_matches('"').to_string())
        .unwrap_or(reference.filename);
    let format = filename.rsplit('.').next().unwrap_or("zip").to_ascii_lowercase();
    PluginResult::Ok(SubtitlePluginDownloadResponse {
        content_base64: BASE64.encode(&bytes),
        format,
        filename: Some(filename),
        content_type: response.headers().get("content-type").cloned(),
    })
}

fn set_form_value(form: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some((_, current)) = form.iter_mut().find(|(name, _)| name == key) { *current = value.into(); }
    else { form.push((key.into(), value.into())); }
}
fn encode_form(form: &[(String, String)]) -> String {
    form_urlencoded::Serializer::new(String::new()).extend_pairs(form.iter().map(|(k,v)| (k.as_str(),v.as_str()))).finish()
}
fn search_count(html: &str) -> Option<usize> {
    let start = html.find("<!--pesquisas:")? + "<!--pesquisas:".len();
    let end = html[start..].find("-->")? + start;
    html[start..end].trim().parse().ok()
}
fn result_pages(html: &str) -> usize {
    let document = Html::parse_document(html);
    let pager = Selector::parse("div.pager_bar").unwrap();
    let text = document.select(&pager).next().map(|e| e.text().collect::<String>()).unwrap_or_default();
    let count = text.split('(').nth(1).and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
    ((count / 10) + 1).min(6)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(value: &str) -> (String, String) { ("Set-Cookie".into(), value.into()) }

    #[test]
    fn keeps_every_set_cookie_and_detects_login() {
        let mut jar = Vec::new();
        apply_set_cookies(&mut jar, &[h("phpbb3_x_u=1; expires=Wed, 21-Dec-2027 10:00:00 GMT; path=/"), h("phpbb3_x_sid=abc; path=/")]);
        assert!(!is_logged_in(&jar));
        apply_set_cookies(&mut jar, &[
            h("phpbb3_x_u=4242; expires=Wed, 21-Dec-2027 10:00:00 GMT; path=/"),
            h("phpbb3_x_sid=def; path=/; HttpOnly"),
        ]);
        assert!(is_logged_in(&jar));
        assert_eq!(cookie_header(&jar), "phpbb3_x_u=4242; phpbb3_x_sid=def");
    }

    #[test]
    fn splits_folded_set_cookie_values() {
        let folded = "a=1; expires=Wed, 21-Dec-2027 10:00:00 GMT; path=/, b=2; path=/, c=3";
        let parts = split_set_cookie(folded);
        assert_eq!(parts.len(), 3);
        assert!(parts[0].starts_with("a=1") && parts[0].contains("GMT"));
        let mut jar = Vec::new();
        apply_set_cookies(&mut jar, &[h(folded)]);
        assert_eq!(cookie_header(&jar), "a=1; b=2; c=3");
    }

    #[test]
    fn deleted_cookie_is_removed() {
        let mut jar = vec![("k".to_string(), "v".to_string())];
        apply_set_cookies(&mut jar, &[h("k=deleted; Max-Age=0; path=/")]);
        assert!(jar.is_empty());
    }

    #[test]
    fn picks_the_login_form_not_the_search_form() {
        let html = r#"<form action="./search.php"><input name="keywords" value=""><input type="submit" name="sr" value="Search"></form>
        <form action="./ucp.php?mode=login&amp;sid=s1" method="post">
          <input type="text" name="username"><input type="password" name="password">
          <input type="checkbox" name="autologin"><input type="checkbox" name="viewonline" checked value="1">
          <input type="hidden" name="redirect" value="./index.php">
          <input type="hidden" name="creation_time" value="123"><input type="hidden" name="form_token" value="tok">
          <input type="hidden" name="sid" value="s1"><input type="submit" name="login" value="Ligue-se">
        </form>"#;
        let (action, form) = login_form(html, "me", "p&ss").unwrap();
        assert_eq!(action, "https://www.legendasdivx.pt/forum/ucp.php?mode=login&sid=s1");
        let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("username"), Some("me"));
        assert_eq!(get("password"), Some("p&ss"));
        assert_eq!(get("form_token"), Some("tok"));
        assert_eq!(get("login"), Some("Ligue-se"));
        assert_eq!(get("keywords"), None);
        assert_eq!(get("sr"), None);
        assert_eq!(get("autologin"), None);
    }
}
