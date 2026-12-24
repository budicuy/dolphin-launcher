use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

const EN_JSON: &str = include_str!("../locales/en.json");
const ID_JSON: &str = include_str!("../locales/id.json");
const MS_MY_JSON: &str = include_str!("../locales/ms_MY.json");
const FIL_PH_JSON: &str = include_str!("../locales/fil_PH.json");
const VI_VN_JSON: &str = include_str!("../locales/vi_VN.json");
const TH_TH_JSON: &str = include_str!("../locales/th_TH.json");
const ZH_CN_JSON: &str = include_str!("../locales/zh_CN.json");
const ZH_TW_JSON: &str = include_str!("../locales/zh_TW.json");
const JA_JP_JSON: &str = include_str!("../locales/ja_JP.json");
const KO_KR_JSON: &str = include_str!("../locales/ko_KR.json");
const HI_IN_JSON: &str = include_str!("../locales/hi_IN.json");
const BN_BD_JSON: &str = include_str!("../locales/bn_BD.json");
const RU_RU_JSON: &str = include_str!("../locales/ru_RU.json");
const ES_ES_JSON: &str = include_str!("../locales/es_ES.json");
const PT_BR_JSON: &str = include_str!("../locales/pt_BR.json");
const FR_FR_JSON: &str = include_str!("../locales/fr_FR.json");
const DE_DE_JSON: &str = include_str!("../locales/de_DE.json");
const TR_TR_JSON: &str = include_str!("../locales/tr_TR.json");
const IT_IT_JSON: &str = include_str!("../locales/it_IT.json");
const PL_PL_JSON: &str = include_str!("../locales/pl_PL.json");

static EN_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static ID_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static MS_MY_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static FIL_PH_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static VI_VN_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static TH_TH_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static ZH_CN_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static ZH_TW_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static JA_JP_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static KO_KR_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static HI_IN_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static BN_BD_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static RU_RU_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static ES_ES_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static PT_BR_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static FR_FR_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static DE_DE_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static TR_TR_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static IT_IT_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
static PL_PL_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppLocale {
    #[default]
    EnUs,
    IdId,
    MsMy,
    FilPh,
    ViVn,
    ThTh,
    ZhCn,
    ZhTw,
    JaJp,
    KoKr,
    HiIn,
    BnBd,
    RuRu,
    EsEs,
    PtBr,
    FrFr,
    DeDe,
    TrTr,
    ItIt,
    PlPl,
}

impl AppLocale {
    pub const ALL: &'static [AppLocale] = &[
        AppLocale::EnUs,
        AppLocale::IdId,
        AppLocale::MsMy,
        AppLocale::FilPh,
        AppLocale::ViVn,
        AppLocale::ThTh,
        AppLocale::ZhCn,
        AppLocale::ZhTw,
        AppLocale::JaJp,
        AppLocale::KoKr,
        AppLocale::HiIn,
        AppLocale::BnBd,
        AppLocale::RuRu,
        AppLocale::EsEs,
        AppLocale::PtBr,
        AppLocale::FrFr,
        AppLocale::DeDe,
        AppLocale::TrTr,
        AppLocale::ItIt,
        AppLocale::PlPl,
    ];

    pub fn from_code(code: &str) -> AppLocale {
        let base = code
            .trim()
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .replace('-', "_");

        match base.as_str() {
            "id" => AppLocale::IdId,
            "ms" => AppLocale::MsMy,
            "fil" | "tl" => AppLocale::FilPh,
            "vi" => AppLocale::ViVn,
            "th" => AppLocale::ThTh,
            "zh" | "zh_cn" | "zh_sg" | "zh_hans" => AppLocale::ZhCn,
            "zh_tw" | "zh_hk" | "zh_mo" | "zh_hant" => AppLocale::ZhTw,
            "ja" => AppLocale::JaJp,
            "ko" => AppLocale::KoKr,
            "hi" => AppLocale::HiIn,
            "bn" => AppLocale::BnBd,
            "ru" => AppLocale::RuRu,
            "es" => AppLocale::EsEs,
            "pt" | "pt_br" => AppLocale::PtBr,
            "fr" => AppLocale::FrFr,
            "de" => AppLocale::DeDe,
            "tr" => AppLocale::TrTr,
            "it" => AppLocale::ItIt,
            "pl" => AppLocale::PlPl,
            s if s.starts_with("id_") => AppLocale::IdId,
            s if s.starts_with("ms_") => AppLocale::MsMy,
            s if s.starts_with("fil_") || s.starts_with("tl_") => AppLocale::FilPh,
            s if s.starts_with("vi_") => AppLocale::ViVn,
            s if s.starts_with("th_") => AppLocale::ThTh,
            s if s.starts_with("zh_hant_") => AppLocale::ZhTw,
            s if s.starts_with("zh_hans_") => AppLocale::ZhCn,
            s if s.starts_with("ja_") => AppLocale::JaJp,
            s if s.starts_with("ko_") => AppLocale::KoKr,
            s if s.starts_with("hi_") => AppLocale::HiIn,
            s if s.starts_with("bn_") => AppLocale::BnBd,
            s if s.starts_with("ru_") => AppLocale::RuRu,
            s if s.starts_with("es_") => AppLocale::EsEs,
            s if s.starts_with("pt_") => AppLocale::PtBr,
            s if s.starts_with("fr_") => AppLocale::FrFr,
            s if s.starts_with("de_") => AppLocale::DeDe,
            s if s.starts_with("tr_") => AppLocale::TrTr,
            s if s.starts_with("it_") => AppLocale::ItIt,
            s if s.starts_with("pl_") => AppLocale::PlPl,
            _ => AppLocale::EnUs,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            AppLocale::EnUs => "en_US",
            AppLocale::IdId => "id_ID",
            AppLocale::MsMy => "ms_MY",
            AppLocale::FilPh => "fil_PH",
            AppLocale::ViVn => "vi_VN",
            AppLocale::ThTh => "th_TH",
            AppLocale::ZhCn => "zh_CN",
            AppLocale::ZhTw => "zh_TW",
            AppLocale::JaJp => "ja_JP",
            AppLocale::KoKr => "ko_KR",
            AppLocale::HiIn => "hi_IN",
            AppLocale::BnBd => "bn_BD",
            AppLocale::RuRu => "ru_RU",
            AppLocale::EsEs => "es_ES",
            AppLocale::PtBr => "pt_BR",
            AppLocale::FrFr => "fr_FR",
            AppLocale::DeDe => "de_DE",
            AppLocale::TrTr => "tr_TR",
            AppLocale::ItIt => "it_IT",
            AppLocale::PlPl => "pl_PL",
        }
    }

    pub fn native_label(self) -> &'static str {
        match self {
            AppLocale::EnUs => "English",
            AppLocale::IdId => "Bahasa Indonesia",
            AppLocale::MsMy => "Bahasa Melayu",
            AppLocale::FilPh => "Filipino",
            AppLocale::ViVn => "Tiếng Việt",
            AppLocale::ThTh => "ไทย",
            AppLocale::ZhCn => "简体中文",
            AppLocale::ZhTw => "繁體中文",
            AppLocale::JaJp => "日本語",
            AppLocale::KoKr => "한국어",
            AppLocale::HiIn => "हिन्दी",
            AppLocale::BnBd => "বাংলা",
            AppLocale::RuRu => "Русский",
            AppLocale::EsEs => "Español",
            AppLocale::PtBr => "Português (Brasil)",
            AppLocale::FrFr => "Français",
            AppLocale::DeDe => "Deutsch",
            AppLocale::TrTr => "Türkçe",
            AppLocale::ItIt => "Italiano",
            AppLocale::PlPl => "Polski",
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
        AppLocale::MsMy => MS_MY_CATALOG.get_or_init(|| parse_catalog(MS_MY_JSON)),
        AppLocale::FilPh => FIL_PH_CATALOG.get_or_init(|| parse_catalog(FIL_PH_JSON)),
        AppLocale::ViVn => VI_VN_CATALOG.get_or_init(|| parse_catalog(VI_VN_JSON)),
        AppLocale::ThTh => TH_TH_CATALOG.get_or_init(|| parse_catalog(TH_TH_JSON)),
        AppLocale::ZhCn => ZH_CN_CATALOG.get_or_init(|| parse_catalog(ZH_CN_JSON)),
        AppLocale::ZhTw => ZH_TW_CATALOG.get_or_init(|| parse_catalog(ZH_TW_JSON)),
        AppLocale::JaJp => JA_JP_CATALOG.get_or_init(|| parse_catalog(JA_JP_JSON)),
        AppLocale::KoKr => KO_KR_CATALOG.get_or_init(|| parse_catalog(KO_KR_JSON)),
        AppLocale::HiIn => HI_IN_CATALOG.get_or_init(|| parse_catalog(HI_IN_JSON)),
        AppLocale::BnBd => BN_BD_CATALOG.get_or_init(|| parse_catalog(BN_BD_JSON)),
        AppLocale::RuRu => RU_RU_CATALOG.get_or_init(|| parse_catalog(RU_RU_JSON)),
        AppLocale::EsEs => ES_ES_CATALOG.get_or_init(|| parse_catalog(ES_ES_JSON)),
        AppLocale::PtBr => PT_BR_CATALOG.get_or_init(|| parse_catalog(PT_BR_JSON)),
        AppLocale::FrFr => FR_FR_CATALOG.get_or_init(|| parse_catalog(FR_FR_JSON)),
        AppLocale::DeDe => DE_DE_CATALOG.get_or_init(|| parse_catalog(DE_DE_JSON)),
        AppLocale::TrTr => TR_TR_CATALOG.get_or_init(|| parse_catalog(TR_TR_JSON)),
        AppLocale::ItIt => IT_IT_CATALOG.get_or_init(|| parse_catalog(IT_IT_JSON)),
        AppLocale::PlPl => PL_PL_CATALOG.get_or_init(|| parse_catalog(PL_PL_JSON)),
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
        assert_eq!(AppLocale::from_code("xx_YY"), AppLocale::EnUs);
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

    #[test]
    fn all_twenty_locales_aliases_and_smoke_formatting() {
        assert_eq!(AppLocale::ALL.len(), 20);
        assert_eq!(AppLocale::ALL[0], AppLocale::EnUs);
        assert_eq!(AppLocale::ALL[1], AppLocale::IdId);

        let alias_cases = [
            ("ja_JP.UTF-8", AppLocale::JaJp),
            ("zh-Hant-HK", AppLocale::ZhTw),
            ("zh_MO", AppLocale::ZhTw),
            ("zh_SG", AppLocale::ZhCn),
            ("zh_Hans_CN.UTF-8", AppLocale::ZhCn),
            ("tl_PH", AppLocale::FilPh),
            ("fil-PH", AppLocale::FilPh),
            ("pt", AppLocale::PtBr),
            ("pt_PT.UTF-8", AppLocale::PtBr),
            ("es-419", AppLocale::EsEs),
            ("fr_CA@euro", AppLocale::FrFr),
            ("ms-MY", AppLocale::MsMy),
            ("hi_IN.UTF-8", AppLocale::HiIn),
            ("bn-BD", AppLocale::BnBd),
            ("ko_KR.UTF-8", AppLocale::KoKr),
            ("ru_RU.UTF-8", AppLocale::RuRu),
            ("de_AT", AppLocale::DeDe),
            ("tr_TR", AppLocale::TrTr),
            ("it_CH", AppLocale::ItIt),
            ("pl_PL", AppLocale::PlPl),
            ("vi_VN", AppLocale::ViVn),
            ("th_TH", AppLocale::ThTh),
            ("xx_YY", AppLocale::EnUs),
        ];
        for (input, expected) in alias_cases {
            assert_eq!(
                AppLocale::from_code(input),
                expected,
                "unexpected locale mapping for {input:?}"
            );
        }

        for &locale in AppLocale::ALL {
            assert!(!tr(locale, "home.play").trim().is_empty());
            let badge = tf(locale, "home.update_ready_badge", &[("version", "2.1.0")]);
            assert!(
                badge.contains("2.1.0"),
                "badge missing version for {}: {badge:?}",
                locale.code()
            );
            assert_eq!(AppLocale::from_code(locale.code()), locale);
            assert!(!locale.native_label().trim().is_empty());
        }
    }
}
