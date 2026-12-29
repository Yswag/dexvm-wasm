use crate::vm::native::*;

pub fn lazy_opaque_locale(vm: &mut Vm) -> JValue {
    let Ok(class) = vm.ensure_class_by_desc("Ljava/util/Locale;") else {
        return JValue::Null;
    };
    JValue::Obj(
        vm.arena
            .alloc(class, Vec::new(), Some(Native::Str("en-US".into()))),
    )
}

// Locale constants (e.g. Locale.US) used by `String.lowercase(Locale)` etc.
macro_rules! locale_const {
    ($name:ident, $tag:expr) => {
        pub fn $name(vm: &mut Vm) -> JValue {
            let Ok(class) = vm.ensure_class_by_desc("Ljava/util/Locale;") else {
                return JValue::Null;
            };
            JValue::Obj(
                vm.arena
                    .alloc(class, Vec::new(), Some(Native::Str($tag.into()))),
            )
        }
    };
}
locale_const!(lazy_locale_us, "en-US");
locale_const!(lazy_locale_uk, "en-GB");
locale_const!(lazy_locale_canada, "en-CA");
locale_const!(lazy_locale_japan, "ja-JP");
locale_const!(lazy_locale_korea, "ko-KR");
locale_const!(lazy_locale_china, "zh-CN");
locale_const!(lazy_locale_france, "fr-FR");
locale_const!(lazy_locale_germany, "de-DE");
locale_const!(lazy_locale_italy, "it-IT");
locale_const!(lazy_locale_french, "fr");
locale_const!(lazy_locale_italian, "it");

// java.util.Locale host shims.

// java.util.Locale
// ---------------------------------------------------------------------------

pub(crate) fn locale_get_default(vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(lazy_opaque_locale(vm))
}

pub(crate) fn locale_init(vm: &mut Vm, args: &[JValue]) -> R {
    let lang = if args.len() > 1 && !args[1].is_null_ref() {
        jstr(vm, args[1])?
    } else {
        String::new()
    };
    let country = if args.len() > 2 && !args[2].is_null_ref() {
        jstr(vm, args[2])?
    } else {
        String::new()
    };
    let variant = if args.len() > 3 && !args[3].is_null_ref() {
        jstr(vm, args[3])?
    } else {
        String::new()
    };
    let mut tag = lang;
    if !country.is_empty() {
        if !tag.is_empty() {
            tag.push('-');
        }
        tag.push_str(&country);
    }
    if !variant.is_empty() {
        if !tag.is_empty() {
            tag.push('-');
        }
        tag.push_str(&variant);
    }
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Str(dst) => *dst = tag,
        _ => *n = Native::Str(tag),
    }
    Ok(JValue::Null)
}

pub(crate) fn locale_tag(vm: &mut Vm, v: JValue) -> String {
    match payload(vm, v) {
        Some(Native::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// `zh_TW` or, with a script, `zh_TW_#Hant`.
pub(crate) fn locale_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    let mut parts = tag.split(['_', '-']);
    let language = parts.next().unwrap_or("").to_string();
    let (mut country, mut script, mut variant) = (String::new(), String::new(), String::new());
    for part in parts {
        match part.len() {
            4 if country.is_empty() && part.bytes().all(|b| b.is_ascii_alphabetic()) => {
                script = format!("_#{part}");
            }
            2 | 3 if country.is_empty() => country = part.to_ascii_uppercase(),
            _ => variant = format!("_{part}"),
        }
    }
    let country = if country.is_empty() && variant.is_empty() && script.is_empty() {
        String::new()
    } else {
        format!("_{country}")
    };
    Ok(new_str(vm, &format!("{language}{country}{variant}{script}")))
}

pub(crate) fn locale_get_language(vm: &mut Vm, args: &[JValue]) -> R {
    let lang = locale_tag(vm, args[0])
        .split(['_', '-'])
        .next()
        .unwrap_or("")
        .to_string();
    Ok(new_str(vm, &lang))
}

fn locale_country_of(tag: &str) -> String {
    for part in tag.split(['_', '-']).skip(1) {
        let is_region = (part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()))
            || (part.len() == 3 && part.chars().all(|c| c.is_ascii_digit()));
        if is_region {
            return part.to_ascii_uppercase();
        }
    }
    String::new()
}

fn locale_script_of(tag: &str) -> String {
    for part in tag.split(['_', '-']).skip(1) {
        if part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut chars = part.chars();
            let mut out = String::new();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(&chars.as_str().to_ascii_lowercase());
            }
            return out;
        }
    }
    String::new()
}

pub(crate) fn locale_get_country(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    Ok(new_str(vm, &locale_country_of(&tag)))
}

fn locale_get_script(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    Ok(new_str(vm, &locale_script_of(&tag)))
}

fn language_display_name(code: &str) -> String {
    let lower = code.to_ascii_lowercase();
    let name = match lower.as_str() {
        "en" => "English",
        "ja" => "Japanese",
        "zh" => "Chinese",
        "ko" => "Korean",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "it" => "Italian",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "ar" => "Arabic",
        "id" => "Indonesian",
        "th" => "Thai",
        "vi" => "Vietnamese",
        "hi" => "Hindi",
        "tr" => "Turkish",
        "pl" => "Polish",
        "nl" => "Dutch",
        "uk" => "Ukrainian",
        "cs" => "Czech",
        "ro" => "Romanian",
        "hu" => "Hungarian",
        "el" => "Greek",
        "he" => "Hebrew",
        "fa" => "Persian",
        "ms" => "Malay",
        "tl" => "Tagalog",
        "fil" => "Filipino",
        "bn" => "Bengali",
        "ur" => "Urdu",
        "sv" => "Swedish",
        "no" => "Norwegian",
        "nb" => "Norwegian Bokmål",
        "nn" => "Norwegian Nynorsk",
        "da" => "Danish",
        "fi" => "Finnish",
        "ca" => "Catalan",
        "hr" => "Croatian",
        "sr" => "Serbian",
        "sk" => "Slovak",
        "bg" => "Bulgarian",
        "lt" => "Lithuanian",
        "lv" => "Latvian",
        "et" => "Estonian",
        "sl" => "Slovenian",
        "is" => "Icelandic",
        "sq" => "Albanian",
        "az" => "Azerbaijani",
        "be" => "Belarusian",
        "bs" => "Bosnian",
        "eu" => "Basque",
        "gl" => "Galician",
        "ka" => "Georgian",
        "kk" => "Kazakh",
        "km" => "Khmer",
        "lo" => "Lao",
        "mk" => "Macedonian",
        "ml" => "Malayalam",
        "mr" => "Marathi",
        "mn" => "Mongolian",
        "my" => "Burmese",
        "ne" => "Nepali",
        "pa" => "Punjabi",
        "si" => "Sinhala",
        "sw" => "Swahili",
        "ta" => "Tamil",
        "te" => "Telugu",
        "uz" => "Uzbek",
        "yo" => "Yoruba",
        "zu" => "Zulu",
        "af" => "Afrikaans",
        "am" => "Amharic",
        "hy" => "Armenian",
        "gu" => "Gujarati",
        "kn" => "Kannada",
        "mt" => "Maltese",
        _ => "",
    };
    if name.is_empty() {
        code.to_string()
    } else {
        name.to_string()
    }
}

fn country_display_name(code: &str) -> String {
    let upper = code.to_ascii_uppercase();
    let name = match upper.as_str() {
        "US" => "United States",
        "GB" | "UK" => "United Kingdom",
        "CN" => "China",
        "TW" => "Taiwan",
        "JP" => "Japan",
        "KR" => "South Korea",
        "KP" => "North Korea",
        "DE" => "Germany",
        "FR" => "France",
        "IT" => "Italy",
        "ES" => "Spain",
        "PT" => "Portugal",
        "BR" => "Brazil",
        "RU" => "Russia",
        "CA" => "Canada",
        "AU" => "Australia",
        "IN" => "India",
        "ID" => "Indonesia",
        "TH" => "Thailand",
        "VN" => "Vietnam",
        "TR" => "Turkey",
        "PL" => "Poland",
        "NL" => "Netherlands",
        "UA" => "Ukraine",
        "CZ" => "Czechia",
        "RO" => "Romania",
        "HU" => "Hungary",
        "GR" => "Greece",
        "IL" => "Israel",
        "IR" => "Iran",
        "MY" => "Malaysia",
        "PH" => "Philippines",
        "BD" => "Bangladesh",
        "PK" => "Pakistan",
        "SE" => "Sweden",
        "NO" => "Norway",
        "DK" => "Denmark",
        "FI" => "Finland",
        "MX" => "Mexico",
        "AR" => "Argentina",
        "CL" => "Chile",
        "CO" => "Colombia",
        "PE" => "Peru",
        "EG" => "Egypt",
        "SA" => "Saudi Arabia",
        "AE" => "United Arab Emirates",
        "SG" => "Singapore",
        "HK" => "Hong Kong",
        "MO" => "Macao",
        "CH" => "Switzerland",
        "AT" => "Austria",
        "BE" => "Belgium",
        "IE" => "Ireland",
        "NZ" => "New Zealand",
        "SK" => "Slovakia",
        "SI" => "Slovenia",
        "HR" => "Croatia",
        "RS" => "Serbia",
        "BG" => "Bulgaria",
        "LT" => "Lithuania",
        "LV" => "Latvia",
        "EE" => "Estonia",
        "IS" => "Iceland",
        "LU" => "Luxembourg",
        "QA" => "Qatar",
        "KW" => "Kuwait",
        "ZA" => "South Africa",
        "NG" => "Nigeria",
        "KE" => "Kenya",
        "MA" => "Morocco",
        _ => "",
    };
    if name.is_empty() {
        upper
    } else {
        name.to_string()
    }
}

fn script_display_name(code: &str) -> String {
    let name = match code {
        "Latn" => "Latin",
        "Cyrl" => "Cyrillic",
        "Grek" => "Greek",
        "Arab" => "Arabic",
        "Hebr" => "Hebrew",
        "Deva" => "Devanagari",
        "Thai" => "Thai",
        "Hans" => "Simplified Han",
        "Hant" => "Traditional Han",
        "Hani" => "Han",
        "Hang" => "Hangul",
        "Jpan" => "Japanese",
        "Kore" => "Korean",
        "Beng" => "Bengali",
        "Taml" => "Tamil",
        "Telu" => "Telugu",
        "Geor" => "Georgian",
        "Armn" => "Armenian",
        _ => "",
    };
    if name.is_empty() {
        code.to_string()
    } else {
        name.to_string()
    }
}

fn locale_get_display_language(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    let code = tag.split(['_', '-']).next().unwrap_or("");
    Ok(new_str(vm, &language_display_name(code)))
}

fn locale_get_display_country(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    Ok(new_str(vm, &country_display_name(&locale_country_of(&tag))))
}

fn locale_get_display_script(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    Ok(new_str(vm, &script_display_name(&locale_script_of(&tag))))
}

fn locale_get_display_name(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]);
    let lang = tag
        .split(['_', '-'])
        .next()
        .map(language_display_name)
        .unwrap_or_default();
    let country = country_display_name(&locale_country_of(&tag));
    let name = if lang.is_empty() {
        country
    } else if country.is_empty() {
        lang
    } else {
        format!("{lang} ({country})")
    };
    Ok(new_str(vm, &name))
}

pub(crate) fn locale_for_language_tag(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = jstr(vm, args[0])?;
    alloc(vm, "Ljava/util/Locale;", Native::Str(tag))
}

pub(crate) fn locale_to_language_tag(vm: &mut Vm, args: &[JValue]) -> R {
    let tag = locale_tag(vm, args[0]).replace('_', "-");
    Ok(new_str(vm, &tag))
}

fn locale_builder_segments(vm: &Vm, v: JValue) -> Option<Vec<String>> {
    match payload(vm, v) {
        Some(Native::Str(s)) => Some(s.split('\u{1f}').map(str::to_string).collect()),
        _ => None,
    }
}

fn locale_builder_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    let Some(object) = vm.arena.objects.get_mut(id as usize) else {
        return Err(npe(vm));
    };
    object.native = Some(Native::Str("\u{1f}\u{1f}\u{1f}".into()));
    Ok(JValue::Null)
}

fn locale_builder_set(vm: &mut Vm, args: &[JValue], slot: usize) -> R {
    let value = jstr(vm, args[1])?;
    let mut parts = locale_builder_segments(vm, args[0]).ok_or_else(|| npe(vm))?;
    while parts.len() < 4 {
        parts.push(String::new());
    }
    parts[slot] = value;
    let Some(Native::Str(s)) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *s = parts.join("\u{1f}");
    Ok(args[0])
}

pub(crate) fn locale_builder_set_language(vm: &mut Vm, args: &[JValue]) -> R {
    locale_builder_set(vm, args, 0)
}
pub(crate) fn locale_builder_set_script(vm: &mut Vm, args: &[JValue]) -> R {
    locale_builder_set(vm, args, 1)
}
pub(crate) fn locale_builder_set_region(vm: &mut Vm, args: &[JValue]) -> R {
    locale_builder_set(vm, args, 2)
}
pub(crate) fn locale_builder_set_variant(vm: &mut Vm, args: &[JValue]) -> R {
    locale_builder_set(vm, args, 3)
}

pub(crate) fn locale_builder_build(vm: &mut Vm, args: &[JValue]) -> R {
    let parts = locale_builder_segments(vm, args[0]).ok_or_else(|| npe(vm))?;
    let mut tag = parts.first().cloned().unwrap_or_default();
    for part in parts.iter().skip(1) {
        if !part.is_empty() {
            tag.push('-');
            tag.push_str(part);
        }
    }
    alloc(vm, "Ljava/util/Locale;", Native::Str(tag))
}

/// Native methods for Ljava/util/Locale;
/// ISO 639-1 codes, as returned by `Locale.getISOLanguages()`.
const ISO_LANGUAGES: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch \
    co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga \
    gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja \
    jv ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv \
    mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or \
    os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl sm sn so sq sr \
    ss st su sv sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi \
    vo wa wo xh yi yo za zh zu";

fn locale_get_iso_languages(vm: &mut Vm, _args: &[JValue]) -> R {
    let codes: Vec<JValue> = ISO_LANGUAGES
        .split_whitespace()
        .map(|code| new_str(vm, code))
        .collect();
    alloc_arr(vm, "Ljava/lang/String;", codes.len(), move || {
        ArrayData::Obj(codes)
    })
}

/// ISO 639-1 codes, each followed by its ISO 639-2 code.
const ISO3_LANGUAGES: &str = "\
    aaaar ababk aeave afafr akaka amamh anarg arara asasm avava ayaym azaze babak bebel \
    bgbul bhbih bibis bmbam bnben bobod brbre bsbos cacat ceche chcha cocos crcre csces \
    cuchu cvchv cycym dadan dedeu dvdiv dzdzo eeewe elell eneng eoepo esspa etest eueus \
    fafas ffful fifin fjfij fofao frfra fyfry gagle gdgla glglg gngrn guguj gvglv hahau \
    heheb hihin hohmo hrhrv hthat huhun hyhye hzher iaina idind ieile igibo iiiii ikipk \
    inind ioido isisl itita iuiku iwheb jajpn jiyid jvjav kakat kgkon kikik kjkua kkkaz \
    klkal kmkhm knkan kokor krkau kskas kukur kvkom kwcor kykir lalat lbltz lglug lilim \
    lnlin lolao ltlit lulub lvlav mgmlg mhmah mimri mkmkd mlmal mnmon momol mrmar msmsa \
    mtmlt mymya nanau nbnob ndnde nenep ngndo nlnld nnnno nonor nrnbl nvnav nynya ococi \
    ojoji omorm orori ososs papan pipli plpol pspus ptpor quque rmroh rnrun roron rurus \
    rwkin sasan scsrd sdsnd sesme sgsag sisin skslk slslv smsmo snsna sosom sqsqi srsrp \
    ssssw stsot susun svswe swswa tatam tetel tgtgk ththa titir tktuk tltgl tntsn toton \
    trtur tstso tttat twtwi tytah uguig ukukr ururd uzuzb veven vivie vovol wawln wowol \
    xhxho yiyid yoyor zazha zhzho zuzul \
";

fn locale_get_iso3_language(vm: &mut Vm, args: &[JValue]) -> R {
    let language = locale_get_language(vm, args)?;
    let language = jstr(vm, language)?;
    if language.is_empty() || language.len() == 3 {
        return Ok(new_str(vm, &language));
    }
    let iso3 = ISO3_LANGUAGES
        .split_whitespace()
        .find_map(|entry| entry.strip_prefix(language.as_str()).filter(|rest| rest.len() == 3));
    match iso3 {
        Some(iso3) => Ok(new_str(vm, iso3)),
        None => {
            let message = format!("Couldn't find 3-letter language code for {language}");
            let class = "Ljava/util/MissingResourceException;";
            Err(NatErr::Throw(vm.throwable_of(class, message)))
        }
    }
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/util/Locale;", "getISO3Language", "()Ljava/lang/String;", true, locale_get_iso3_language),
    ne!("Ljava/util/Locale;", "getISOLanguages", "()[Ljava/lang/String;", false, locale_get_iso_languages),
    ne!(
        "Ljava/util/Locale;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        locale_init
    ),
    ne!(
        "Ljava/util/Locale;",
        "<init>",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        true,
        locale_init
    ),
    ne!(
        "Ljava/util/Locale;",
        "<init>",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
        true,
        locale_init
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDefault",
        "()Ljava/util/Locale;",
        false,
        locale_get_default
    ),
    ne!(
        "Ljava/util/Locale;",
        "toString",
        "()Ljava/lang/String;",
        true,
        locale_to_string
    ),
    ne!(
        "Ljava/util/Locale;",
        "getLanguage",
        "()Ljava/lang/String;",
        true,
        locale_get_language
    ),
    ne!(
        "Ljava/util/Locale;",
        "getCountry",
        "()Ljava/lang/String;",
        true,
        locale_get_country
    ),
    ne!(
        "Ljava/util/Locale;",
        "forLanguageTag",
        "(Ljava/lang/String;)Ljava/util/Locale;",
        false,
        locale_for_language_tag
    ),
    ne!(
        "Ljava/util/Locale;",
        "getScript",
        "()Ljava/lang/String;",
        true,
        locale_get_script
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayLanguage",
        "()Ljava/lang/String;",
        true,
        locale_get_display_language
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayLanguage",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        locale_get_display_language
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayCountry",
        "()Ljava/lang/String;",
        true,
        locale_get_display_country
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayCountry",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        locale_get_display_country
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayScript",
        "()Ljava/lang/String;",
        true,
        locale_get_display_script
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayScript",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        locale_get_display_script
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayName",
        "()Ljava/lang/String;",
        true,
        locale_get_display_name
    ),
    ne!(
        "Ljava/util/Locale;",
        "getDisplayName",
        "(Ljava/util/Locale;)Ljava/lang/String;",
        true,
        locale_get_display_name
    ),
    ne!(
        "Ljava/util/Locale;",
        "toLanguageTag",
        "()Ljava/lang/String;",
        true,
        locale_to_language_tag
    ),
    ne!(
        "Ljava/util/Locale$Builder;",
        "<init>",
        "()V",
        true,
        locale_builder_init
    ),
    ne!(
        "Ljava/util/Locale$Builder;",
        "setLanguage",
        "(Ljava/lang/String;)Ljava/util/Locale$Builder;",
        true,
        locale_builder_set_language
    ),
    ne!(
        "Ljava/util/Locale$Builder;",
        "setScript",
        "(Ljava/lang/String;)Ljava/util/Locale$Builder;",
        true,
        locale_builder_set_script
    ),
    ne!(
        "Ljava/util/Locale$Builder;",
        "setRegion",
        "(Ljava/lang/String;)Ljava/util/Locale$Builder;",
        true,
        locale_builder_set_region
    ),
    ne!(
        "Ljava/util/Locale$Builder;",
        "setVariant",
        "(Ljava/lang/String;)Ljava/util/Locale$Builder;",
        true,
        locale_builder_set_variant
    ),
    ne!(
        "Ljava/util/Locale$Builder;",
        "build",
        "()Ljava/util/Locale;",
        true,
        locale_builder_build
    ),
];
