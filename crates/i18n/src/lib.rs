use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

const EN_JSON: &str = include_str!("../locales/en.json");
const ZH_CN_JSON: &str = include_str!("../locales/zh_CN.json");
const ID_JSON: &str = include_str!("../locales/id.json");

static EN_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static ZH_CN_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static ID_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppLocale {
    #[default]
    EnUs,
    IdId,
    ZhCn,
}

impl AppLocale {
    pub const ALL: &'static [AppLocale] = &[AppLocale::EnUs, AppLocale::IdId, AppLocale::ZhCn];

    pub fn from_code(code: &str) -> AppLocale {
        match code.trim().to_ascii_lowercase().as_str() {
            "id" | "id_id" | "id-id" => AppLocale::IdId,
            "zh" | "zh_cn" | "zh-cn" | "zh_hans" | "zh-hans" | "zh-hans-cn" | "zh_hans_cn" => {
                AppLocale::ZhCn
            }
            _ => AppLocale::EnUs,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            AppLocale::EnUs => "en_US",
            AppLocale::IdId => "id_ID",
            AppLocale::ZhCn => "zh_CN",
        }
    }

    pub fn native_label(self) -> &'static str {
        match self {
            AppLocale::EnUs => "English",
            AppLocale::IdId => "Bahasa Indonesia",
            AppLocale::ZhCn => "简体中文",
        }
    }
}

fn parse_catalog(raw: &str) -> HashMap<String, String> {
    serde_json::from_str::<HashMap<String, String>>(raw)
        .expect("embedded locale JSON must be a flat string map")
}

fn catalog_for(locale: AppLocale) -> &'static HashMap<String, String> {
    match locale {
        AppLocale::EnUs => EN_CATALOG.get_or_init(|| parse_catalog(EN_JSON)),
        AppLocale::IdId => ID_CATALOG.get_or_init(|| parse_catalog(ID_JSON)),
        AppLocale::ZhCn => ZH_CN_CATALOG.get_or_init(|| parse_catalog(ZH_CN_JSON)),
    }
}

fn tr_from_maps<'a>(
    primary: &'a HashMap<String, String>,
    fallback: &'a HashMap<String, String>,
    key: &str,
) -> Option<&'a str> {
    primary
        .get(key)
        .or_else(|| fallback.get(key))
        .map(String::as_str)
}

pub fn tr(locale: AppLocale, key: &str) -> &'static str {
    let en = catalog_for(AppLocale::EnUs);
    let active = catalog_for(locale);
    tr_from_maps(active, en, key).unwrap_or("")
}

pub fn tr_or_key(locale: AppLocale, key: &str) -> Cow<'static, str> {
    let en = catalog_for(AppLocale::EnUs);
    let active = catalog_for(locale);
    match tr_from_maps(active, en, key) {
        Some(val) => Cow::Borrowed(val),
        None => Cow::Owned(key.to_string()),
    }
}

pub fn tf(locale: AppLocale, key: &str, args: &[(&str, &str)]) -> String {
    format_template(&tr_or_key(locale, key), args)
}

fn format_template(template: &str, args: &[(&str, &str)]) -> String {
    if args.is_empty() || !template.contains('{') {
        return template.to_string();
    }

    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open_idx) = rest.find('{') {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 1..];
        if let Some(close_idx) = after_open.find('}') {
            let name = &after_open[..close_idx];
            if !name.is_empty()
                && !name.contains('{')
                && let Some((_, val)) = args.iter().find(|(k, _)| *k == name)
            {
                out.push_str(val);
                rest = &after_open[close_idx + 1..];
                continue;
            }
        }
        out.push('{');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn extract_placeholders(s: &str) -> Vec<String> {
        let mut placeholders = Vec::new();
        let mut rest = s;
        while let Some(open_idx) = rest.find('{') {
            let after_open = &rest[open_idx + 1..];
            if let Some(close_idx) = after_open.find('}') {
                let name = &after_open[..close_idx];
                if !name.is_empty() && !name.contains('{') {
                    placeholders.push(name.to_string());
                    rest = &after_open[close_idx + 1..];
                    continue;
                }
            }
            rest = after_open;
        }
        placeholders.sort();
        placeholders
    }

    #[test]
    fn locale_from_code_handles_variants_and_unknown_fallback() {
        assert_eq!(AppLocale::from_code("en_US"), AppLocale::EnUs);
        assert_eq!(AppLocale::from_code("en"), AppLocale::EnUs);
        assert_eq!(AppLocale::from_code("id_ID"), AppLocale::IdId);
        assert_eq!(AppLocale::from_code("id-ID"), AppLocale::IdId);
        assert_eq!(AppLocale::from_code("ID"), AppLocale::IdId);
        assert_eq!(AppLocale::from_code("id"), AppLocale::IdId);
        assert_eq!(AppLocale::from_code("fr_FR"), AppLocale::EnUs);
        assert_eq!(AppLocale::from_code(""), AppLocale::EnUs);
        assert_eq!(AppLocale::EnUs.code(), "en_US");
        assert_eq!(AppLocale::IdId.code(), "id_ID");
        assert_eq!(AppLocale::EnUs.native_label(), "English");
        assert_eq!(AppLocale::IdId.native_label(), "Bahasa Indonesia");
    }

    #[test]
    fn simplified_chinese_is_selectable_and_formats_values() {
        assert!(AppLocale::ALL.contains(&AppLocale::ZhCn));
        for code in ["zh_CN", "zh-CN", "zh", "zh_Hans", "ZH-HANS-CN"] {
            assert_eq!(AppLocale::from_code(code), AppLocale::ZhCn);
        }
        assert_eq!(AppLocale::ZhCn.code(), "zh_CN");
        assert_eq!(AppLocale::ZhCn.native_label(), "简体中文");
        assert_eq!(tr(AppLocale::ZhCn, "home.play"), "开始游戏");
        assert_eq!(
            tf(
                AppLocale::ZhCn,
                "home.update_ready_badge",
                &[("version", "2.1.0")]
            ),
            "可更新至 v2.1.0"
        );
    }

    #[test]
    fn all_locale_catalogs_have_exact_key_parity_and_matching_placeholders() {
        let en = catalog_for(AppLocale::EnUs);
        assert!(
            !en.is_empty(),
            "en.json catalog must not be empty"
        );

        let en_keys: BTreeSet<&String> = en.keys().collect();

        for &locale in AppLocale::ALL {
            let cat = catalog_for(locale);
            let keys: BTreeSet<&String> = cat.keys().collect();
            let missing: Vec<&&String> = en_keys.difference(&keys).collect();
            let extra: Vec<&&String> = keys.difference(&en_keys).collect();
            assert!(
                missing.is_empty() && extra.is_empty(),
                "locale {} key mismatch: missing={:?}, extra={:?}",
                locale.code(),
                missing,
                extra
            );

            for (key, en_val) in en {
                assert!(
                    !en_val.trim().is_empty(),
                    "en.json key `{key}` must not be empty"
                );
                let val = &cat[key];
                assert!(
                    !val.trim().is_empty(),
                    "{} key `{key}` must not be empty",
                    locale.code()
                );
                let en_ph = extract_placeholders(en_val);
                let loc_ph = extract_placeholders(val);
                assert_eq!(
                    en_ph,
                    loc_ph,
                    "placeholder mismatch for key `{key}` in {}",
                    locale.code()
                );
            }
        }
    }

    #[test]
    fn tr_and_tf_resolve_and_format_placeholders_with_english_fallback() {
        assert_eq!(tr(AppLocale::EnUs, "common.cancel"), "Cancel");
        assert_eq!(tr(AppLocale::IdId, "common.cancel"), "Batal");
        assert_eq!(tr(AppLocale::IdId, "missing.unknown.key"), "");
        assert_eq!(
            tr_or_key(AppLocale::IdId, "missing.unknown.key"),
            "missing.unknown.key"
        );

        assert_eq!(
            tf(AppLocale::EnUs, "home.update_ready_badge", &[("version", "2.1.0")]),
            "Update v2.1.0 ready"
        );
        assert_eq!(
            tf(AppLocale::IdId, "home.update_ready_badge", &[("version", "2.1.0")]),
            "Pembaruan v2.1.0 siap"
        );

        // Verify fallback from partial locale map to English map, and single-pass substitution.
        let mut partial_id = HashMap::new();
        partial_id.insert("common.ok".to_string(), "Oke".to_string());
        let en = catalog_for(AppLocale::EnUs);
        assert_eq!(tr_from_maps(&partial_id, en, "common.ok"), Some("Oke"));
        assert_eq!(tr_from_maps(&partial_id, en, "common.cancel"), Some("Cancel"));

        let no_cascade = format_template(
            "{a} and {b}",
            &[("a", "{b}"), ("b", "done")],
        );
        assert_eq!(no_cascade, "{b} and done");

        // Ensure tf falls back to key if missing.
        let formatted = tf(
            AppLocale::EnUs,
            "missing.template.{count}",
            &[("count", "3")],
        );
        assert_eq!(formatted, "missing.template.3");
    }
}
