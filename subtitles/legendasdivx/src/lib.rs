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
use scryer_plugin_pdk::{HttpRequest, PluginSubtitleCommand, PluginSubtitleCommandResult, config, http, plugin_error};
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
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/124 Safari/537.36";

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
            PluginResult::Ok(validate_config()),
        ),
        PluginSubtitleCommand::Search(request) => PluginSubtitleCommandResult::Search(search(&request)),
        PluginSubtitleCommand::Download(request) => PluginSubtitleCommandResult::Download(download(&request)),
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

fn validate_config() -> SubtitlePluginValidateConfigResponse {
    match login() {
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

fn login() -> Result<String, scryer_plugin_pdk::PluginError> {
    let (username, password) = credentials()?;
    let first = http::request::<Vec<u8>>(
        &HttpRequest::new(LOGIN)
            .with_method("GET")
            .with_header("User-Agent", UA)
            .with_header("Accept", "text/html"),
        None,
    ).map_err(|e| plugin_error(PluginErrorCode::UpstreamUnavailable, format!("Could not open LegendasDivx login page: {e}")).build())?;
    if first.status_code() >= 400 {
        return Err(plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx login page returned HTTP {}", first.status_code())).build());
    }
    let initial_cookie_names = cookie_names_from_response(&first);
    let mut cookies = cookies_from_response(&first);
    let html = String::from_utf8_lossy(&first.body()).to_string();
    let document = Html::parse_document(&html);
    let form_selector = Selector::parse("form").unwrap();
    let form_element = document.select(&form_selector).next();
    let form_action = form_element
        .and_then(|form| form.value().attr("action"))
        .and_then(|action| url::Url::parse(LOGIN).ok()?.join(action).ok())
        .map(|url| url.to_string())
        .unwrap_or_else(|| LOGIN.to_string());
    let input_selector = Selector::parse("form input[name]").unwrap();
    let mut form: Vec<(String, String)> = document.select(&input_selector).filter_map(|input| {
        let name = input.value().attr("name")?;
        let value = input.value().attr("value").unwrap_or("");
        Some((name.to_string(), value.to_string()))
    }).collect();
    set_form_value(&mut form, "username", &username);
    set_form_value(&mut form, "password", &password);
    // Keep the submit button's original localized value (e.g. "Ligue-se").
    let body = encode_form(&form);
    let mut request = HttpRequest::new(&form_action)
        .with_method("POST")
        .with_header("User-Agent", UA)
        .with_header("Origin", BASE)
        .with_header("Referer", LOGIN)
        .with_header("Content-Type", "application/x-www-form-urlencoded")
        .with_header("Accept", "text/html");
    if !cookies.is_empty() {
        request = request.with_header("Cookie", cookies.clone());
    }
    let response = http::request(&request, Some(body.into_bytes()))
        .map_err(|e| plugin_error(PluginErrorCode::UpstreamUnavailable, format!("LegendasDivx login request failed: {e}")).build())?;
    let post_cookie_names = cookie_names_from_response(&response);
    let post_set_cookie_header_present = response.headers().get("set-cookie").is_some();
    cookies = merge_cookies(cookies, cookies_from_response(&response));
    if response.status_code() >= 400 {
        return Err(plugin_error(PluginErrorCode::AuthFailed, format!("LegendasDivx login returned HTTP {}", response.status_code())).build());
    }
    let user_cookie = cookies.split(';').any(|part| {
        let mut pair = part.trim().splitn(2, '=');
        let name = pair.next().unwrap_or("");
        let value = pair.next().unwrap_or("");
        name.starts_with("phpbb") && name.ends_with("_u") && value != "1" && !value.is_empty()
    });
    if !user_cookie {
        // Diagnostic only: never expose cookie values, credentials, or session IDs.
        let response_html = String::from_utf8_lossy(&response.body()).to_ascii_lowercase();
        let location = response.headers().get("location").map(String::as_str).unwrap_or("(none)");
        let cookie_names = cookies.split(';')
            .filter_map(|part| part.trim().split('=').next())
            .filter(|name| name.starts_with("phpbb"))
            .collect::<Vec<_>>()
            .join(",");
        let has_logout = response_html.contains("sair/logout") || response_html.contains("logout");
        let has_login_form = response_html.contains("password") && response_html.contains("name");
        return Err(plugin_error(
            PluginErrorCode::AuthFailed,
            format!(
                "LegendasDivx login diagnostic: HTTP {}; redirect={}; initial Set-Cookie names=[{}]; POST Set-Cookie header present={}; POST Set-Cookie names=[{}]; merged phpBB cookies=[{}]; response has logout={}; login form={}.",
                response.status_code(), location, initial_cookie_names, post_set_cookie_header_present, post_cookie_names, cookie_names, has_logout, has_login_form
            )
        ).build());
    }
    Ok(cookies)
}

fn search(request: &SubtitlePluginSearchRequest) -> PluginResult<SubtitlePluginSearchResponse> {
    let cookies = match login() {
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

fn download(request: &SubtitlePluginDownloadRequest) -> PluginResult<SubtitlePluginDownloadResponse> {
    let cookies = match login() {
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

fn cookie_names_from_response(response: &scryer_plugin_pdk::HttpResponse) -> String {
    cookies_from_response(response)
        .split(';')
        .filter_map(|part| part.trim().split('=').next())
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

fn cookies_from_response(response: &scryer_plugin_pdk::HttpResponse) -> String {
    let mut pairs = Vec::new();
    if let Some(value) = response.headers().get("set-cookie") {
        for cookie in value.split(", ") {
            if let Some(pair) = cookie.split(';').next() {
                let pair = pair.trim();
                if pair.contains('=') && !pairs.iter().any(|p: &String| p.split('=').next() == pair.split('=').next()) {
                    pairs.push(pair.to_string());
                }
            }
        }
    }
    pairs.join("; ")
}
fn merge_cookies(old: String, new: String) -> String {
    let mut pairs: Vec<String> = old.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    for item in new.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let key = item.split('=').next().unwrap_or("");
        pairs.retain(|p| p.split('=').next() != Some(key));
        pairs.push(item.to_string());
    }
    pairs.join("; ")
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
