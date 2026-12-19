//! Tracking query parameters, cryptominer/CMP markers, and infrastructure path exemptions.

use crate::host_matches_domain;

const CRYPTOMINER_MARKERS: &[&str] = &[
    "coinhive",
    "coin-hive",
    "authedmine",
    "cryptoloot",
    "crypto-loot",
    "cryptonight",
    "minero.cc",
    "webminepool",
    "webmine.cz",
    "ppoi.org",
    "jsecoin",
    "monerominer",
    "coinimp",
    "webminer",
    "deepminer",
    "ad-miner",
    "browsermine",
    "xmrig",
    "supportxmr",
    "minexmr",
    "nanopool",
    "cryptojacking",
];

const COOKIE_CMP_MARKERS: &[&str] = &[
    "cookielaw",
    "onetrust",
    "cookiebot",
    "privacy-mgmt",
    "quantcast",
    "consensu.org",
    "privacy-center",
    "iubenda",
    "usercentrics",
    "trustarc",
    "trustcommander",
    "osano",
    "termly",
    "cookieyes",
    "cookie-script",
    "consentmanager",
    "cookieconsent",
    "axept.io",
    "ketch",
    "didomi",
    "fundingchoices",
    "cmp",
];

/// Comprehensive Brave/Firefox-grade tracking query parameter list.
/// Preserves OAuth 2.0 / OIDC / application query params (`code`, `state`, `redirect_uri`, etc.).
const TRACKING_QUERY_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_cid",
    "utm_reader",
    "utm_name",
    "utm_pubreferrer",
    "fbclid",
    "fb_action_ids",
    "fb_action_types",
    "fb_source",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "mc_eid",
    "mc_cid",
    "yclid",
    "ysclid",
    "igshid",
    "igsh",
    "_hsenc",
    "_hsmi",
    "hsctatracking",
    "mkt_tok",
    "oly_enc_id",
    "oly_anon_id",
    "vero_id",
    "twclid",
    "ttclid",
    "li_fat_id",
    "scid",
    "s_cid",
    "ref_src",
    "ref_url",
    "spm",
    "wickedid",
    "rb_clickid",
    "_openstat",
    "epik",
    "irclickid",
    "ndclid",
    "srsltid",
    "zanpid",
    "_gl",
    "_ga",
    "pk_campaign",
    "pk_kwd",
    "pk_source",
    "pk_medium",
    "pk_content",
    "mtm_campaign",
    "mtm_source",
    "mtm_medium",
    "mtm_kwd",
    "mtm_content",
    "sc_campaign",
    "sc_channel",
    "sc_content",
    "sc_medium",
    "sc_outcome",
    "sc_geo",
    "trk",
    "trkcampaign",
    "xtor",
    "at_medium",
    "at_campaign",
    "at_creation",
    "at_term",
    "at_identifier",
    "at_platform",
    "at_type",
    "at_custom1",
    "at_custom2",
    "at_custom3",
    "at_custom4",
    "s_kwcid",
    "ef_id",
    "guccounter",
    "guce_referrer",
    "guce_referrer_sig",
    "ncid",
    "vero_conv",
    "rdt_cid",
    "sccid",
    "qclid",
    "tblci",
    "ob_orig_url",
    "_bta_tid",
    "_bta_c",
    "dm_i",
    "ml_subscriber",
    "ml_subscriber_hash",
    "ss_source",
    "ss_campaign_name",
    "ss_campaign_id",
    "ss_campaign_sent_date",
    "ss_email_id",
    "vgo_ee",
    "__s",
    "ck_subscriber_id",
    "sb_referer_host",
    "wickedsource",
    "cmpid",
    "icid",
];

/// OAuth 2.0 / OIDC parameters that MUST NEVER be stripped by tracking-param rules.
const OAUTH_PRESERVED_PARAMS: &[&str] = &[
    "code",
    "state",
    "redirect_uri",
    "scope",
    "nonce",
    "code_challenge",
    "code_challenge_method",
    "response_type",
    "client_id",
    "id_token",
    "access_token",
    "token_type",
    "expires_in",
    "prompt",
    "login_hint",
    "acr_values",
    "response_mode",
    "session_state",
];

pub(crate) fn is_tracking_query_param(lower_key: &str) -> bool {
    if OAUTH_PRESERVED_PARAMS.contains(&lower_key) {
        return false;
    }
    lower_key.starts_with("utm_")
        || lower_key.starts_with("hsa_")
        || lower_key.starts_with("pk_")
        || lower_key.starts_with("mtm_")
        || TRACKING_QUERY_PARAMS.contains(&lower_key)
}

fn is_amazon_host(host: &str) -> bool {
    const AMAZON_HOSTS: &[&str] = &[
        "amazon.com",
        "amazon.co.uk",
        "amazon.de",
        "amazon.fr",
        "amazon.es",
        "amazon.it",
        "amazon.ca",
        "amazon.in",
        "amazon.co.jp",
        "amazon.com.au",
        "amazon.com.br",
        "amazon.com.mx",
        "amazon.com.tr",
        "amazon.nl",
        "amazon.pl",
        "amazon.se",
        "amazon.sg",
        "amazon.ae",
        "amazon.sa",
        "amzn.to",
        "amzn.eu",
    ];
    AMAZON_HOSTS.iter().any(|d| host_matches_domain(host, d))
}

fn is_ebay_host(host: &str) -> bool {
    const EBAY_HOSTS: &[&str] = &[
        "ebay.com",
        "ebay.co.uk",
        "ebay.de",
        "ebay.fr",
        "ebay.es",
        "ebay.it",
        "ebay.ca",
        "ebay.com.au",
    ];
    EBAY_HOSTS.iter().any(|d| host_matches_domain(host, d))
}

pub(crate) fn is_tracking_query_param_for_host(lower_key: &str, host: &str) -> bool {
    if OAUTH_PRESERVED_PARAMS.contains(&lower_key) {
        return false;
    }
    if lower_key == "si" {
        const SI_SHARE_HOSTS: &[&str] = &[
            "youtube.com",
            "youtu.be",
            "spotify.com",
            "tiktok.com",
            "soundcloud.com",
            "twitch.tv",
        ];
        return !host.is_empty() && SI_SHARE_HOSTS.iter().any(|d| host_matches_domain(host, d));
    }
    if !host.is_empty() {
        if (host_matches_domain(host, "youtube.com") || host_matches_domain(host, "youtu.be"))
            && lower_key == "feature"
        {
            return true;
        }
        if host_matches_domain(host, "spotify.com") && lower_key == "nd" {
            return true;
        }
        if is_amazon_host(host)
            && matches!(
                lower_key,
                "ref_"
                    | "ref"
                    | "pd_rd_r"
                    | "pd_rd_w"
                    | "pd_rd_wg"
                    | "pf_rd_p"
                    | "pf_rd_r"
                    | "pf_rd_s"
                    | "pf_rd_t"
                    | "pf_rd_i"
                    | "pf_rd_m"
                    | "qid"
                    | "sr"
                    | "sprefix"
                    | "crid"
                    | "dib"
                    | "dib_tag"
                    | "dchild"
            )
        {
            return true;
        }
        if (host_matches_domain(host, "x.com") || host_matches_domain(host, "twitter.com"))
            && matches!(lower_key, "s" | "t")
        {
            return true;
        }
        if host_matches_domain(host, "reddit.com")
            && matches!(
                lower_key,
                "share_id"
                    | "correlation_id"
                    | "$deep_link"
                    | "ref"
                    | "ref_campaign"
                    | "ref_source"
            )
        {
            return true;
        }
        if host_matches_domain(host, "linkedin.com")
            && matches!(
                lower_key,
                "trkinfo"
                    | "licu"
                    | "lipi"
                    | "midtoken"
                    | "midsig"
                    | "otptoken"
                    | "refid"
                    | "trackingid"
            )
        {
            return true;
        }
        if is_ebay_host(host)
            && matches!(
                lower_key,
                "_trkparms"
                    | "_trksid"
                    | "mkcid"
                    | "mkevt"
                    | "mkrid"
                    | "campid"
                    | "toolid"
                    | "customid"
            )
        {
            return true;
        }
        if host_matches_domain(host, "bilibili.com")
            && matches!(
                lower_key,
                "spm_id_from" | "vd_source" | "from_spmid" | "share_source" | "share_medium"
            )
        {
            return true;
        }
        if (host_matches_domain(host, "aliexpress.com") || host_matches_domain(host, "taobao.com"))
            && matches!(
                lower_key,
                "algo_exp_id"
                    | "algo_pvid"
                    | "btsid"
                    | "aff_fcid"
                    | "aff_fsk"
                    | "aff_platform"
                    | "aff_trace_key"
            )
        {
            return true;
        }
    }
    is_tracking_query_param(lower_key)
}

pub(crate) fn is_gpc_sensitive_auth_host(host: &str) -> bool {
    const AUTH_HOSTS: &[&str] = &[
        "x.com",
        "twitter.com",
        "arkoselabs.com",
        "funcaptcha.com",
        "accounts.google.com",
        "appleid.apple.com",
        "login.microsoftonline.com",
    ];
    !host.is_empty() && AUTH_HOSTS.iter().any(|d| host_matches_domain(host, d))
}

/// Strictly checks ONLY the parsed URL host and path (never query string or fragment) for
/// standard ACME/OIDC `.well-known/`, WAF/CAPTCHA challenges, and critical SSO/onboarding paths.
#[cfg(test)]
pub(crate) fn is_exempt_infrastructure_path(raw_url: &str) -> bool {
    let Some(parts) = crate::parse_url_parts(raw_url) else {
        return false;
    };
    is_exempt_infrastructure_path_parts(&parts.host, &parts.path, &parts.host, "document")
}

fn is_standard_well_known_path(path: &str) -> bool {
    matches!(
        path,
        "/.well-known/openid-configuration"
            | "/.well-known/oauth-authorization-server"
            | "/.well-known/jwks.json"
            | "/.well-known/assetlinks.json"
            | "/.well-known/apple-app-site-association"
            | "/.well-known/security.txt"
            | "/.well-known/change-password"
            | "/.well-known/webfinger"
    ) || path.starts_with("/.well-known/acme-challenge/")
}

fn is_first_party_origin(host: &str, source_host: &str) -> bool {
    !host.is_empty()
        && !source_host.is_empty()
        && (host_matches_domain(host, source_host) || host_matches_domain(source_host, host))
}

pub(crate) fn is_exempt_infrastructure_path_parts(
    host: &str,
    path: &str,
    source_host: &str,
    resource_type: &str,
) -> bool {
    let is_first_party = is_first_party_origin(host, source_host);
    let is_script = resource_type.eq_ignore_ascii_case("script");
    let is_document = resource_type.eq_ignore_ascii_case("document");

    if path.starts_with("/.well-known/") {
        if !is_standard_well_known_path(path) {
            return false;
        }
        // Standard read-only metadata paths: exempt on first-party non-script origins, or top-level document navigations
        return (is_first_party && !is_script) || is_document;
    }

    if path.starts_with("/cdn-cgi/challenge-platform/")
        || path.starts_with("/cdn-cgi/turnstile/")
        || path.starts_with("/cdn-cgi/l/chk_")
    {
        return is_first_party
            || host_matches_domain(host, "challenges.cloudflare.com")
            || host_matches_domain(host, "cloudflare.com");
    }

    // Challenge / CAPTCHA providers (never match query params)
    const CHALLENGE_HOSTS: &[&str] = &[
        "arkoselabs.com",
        "funcaptcha.com",
        "challenges.cloudflare.com",
        "hcaptcha.com",
        "recaptcha.net",
    ];
    if CHALLENGE_HOSTS.iter().any(|d| host_matches_domain(host, d)) {
        return true;
    }
    if (host == "www.google.com" || host == "google.com") && path.starts_with("/recaptcha/") {
        return true;
    }

    // Identity / SSO providers
    if host == "accounts.google.com"
        && (path.starts_with("/gsi/")
            || path.starts_with("/o/oauth2/")
            || path.starts_with("/v3/signin/")
            || path.starts_with("/_/signin/")
            || path.starts_with("/servicelogin")
            || path.starts_with("/checkcookie")
            || path.starts_with("/accountchooser"))
    {
        return true;
    }
    if host_matches_domain(host, "appleid.apple.com")
        || host_matches_domain(host, "appleid.cdn-apple.com")
        || host_matches_domain(host, "login.microsoftonline.com")
    {
        return true;
    }

    // X / Twitter auth, onboarding & guest-session endpoints (prevents EasyPrivacy breakages)
    if host_matches_domain(host, "x.com") || host_matches_domain(host, "twitter.com") {
        const X_AUTH_PREFIXES: &[&str] = &[
            "/i/flow/",
            "/i/js_inst",
            "/1.1/onboarding/",
            "/i/api/1.1/onboarding/",
            "/1.1/guest/activate",
            "/i/api/1.1/guest/activate",
            "/i/api/1.1/graphql/user_flow.json",
            "/1.1/graphql/user_flow.json",
            "/i/api/1.1/graphql/app_context.json",
            "/1.1/graphql/app_context.json",
            "/i/api/1.1/flow/viewer.json",
            "/i/oauth",
            "/oauth/",
            "/account/access",
        ];
        if X_AUTH_PREFIXES.iter().any(|p| path.starts_with(p)) {
            return true;
        }
    }

    false
}

pub(crate) fn is_cryptominer(url: &str, matched_rule: Option<&str>) -> bool {
    let rule = matched_rule.unwrap_or("");
    CRYPTOMINER_MARKERS.iter().any(|m| {
        crate::contains_ascii_ignore_case(url, m) || crate::contains_ascii_ignore_case(rule, m)
    })
}

pub(crate) fn is_cookie_banner_request(url: &str, matched_rule: Option<&str>) -> bool {
    let rule = matched_rule.unwrap_or("");
    COOKIE_CMP_MARKERS.iter().any(|m| {
        crate::contains_ascii_ignore_case(url, m) || crate::contains_ascii_ignore_case(rule, m)
    })
}
