//! Idioma de un texto con los servicios lingüísticos de Windows (ELS): sin red y sin guardar nada.
use windows::{
    core::GUID,
    Win32::Globalization::{MappingFreePropertyBag, MappingFreeServices, MappingGetServices, MappingRecognizeText, ELS_GUID_LANGUAGE_DETECTION, MAPPING_ENUM_OPTIONS, MAPPING_PROPERTY_BAG, MAPPING_SERVICE_INFO},
};

/// Código del idioma más probable ("en", "zh-CN"); `None` si no se reconoce.
pub fn detect(text: &str) -> Option<String> {
    let text: Vec<u16> = text.encode_utf16().take(4000).collect();
    let languages = recognize(&text)?;
    let code = languages.first()?.as_str();
    Some(match code {
        "zh-Hans" | "zh" => "zh-CN".into(),
        "zh-Hant" => "zh-TW".into(),
        "sr-Latn" | "sr-Cyrl" => code.into(),
        // Sin la región: "pt-BR" -> "pt".
        c => c.split('-').next()?.to_owned(),
    })
}
/// De más a menos probable.
fn recognize(text: &[u16]) -> Option<Vec<String>> {
    if text.is_empty() {
        return None;
    }
    // SAFETY: las estructuras llevan su tamaño, viven durante las llamadas y se liberan con sus funciones.
    unsafe {
        let mut guid: GUID = ELS_GUID_LANGUAGE_DETECTION;
        let options = MAPPING_ENUM_OPTIONS { Size: size_of::<MAPPING_ENUM_OPTIONS>(), pGuid: &mut guid, ..Default::default() };
        let (mut services, mut n): (*mut MAPPING_SERVICE_INFO, u32) = (std::ptr::null_mut(), 0);
        MappingGetServices(Some(&options), &mut services, &mut n).ok()?;
        if services.is_null() {
            return None;
        }
        let mut bag = MAPPING_PROPERTY_BAG { Size: size_of::<MAPPING_PROPERTY_BAG>(), ..Default::default() };
        let mut out = None;
        if n > 0 && MappingRecognizeText(services, text, 0, None, &mut bag).is_ok() {
            if bag.dwRangesCount > 0 && !bag.prgResultRanges.is_null() {
                let r = &*bag.prgResultRanges;
                // Lista de cadenas terminadas en cero, con una vacía al final.
                let data = std::slice::from_raw_parts(r.pData.cast::<u16>(), r.dwDataSize as usize / 2);
                out = Some(data.split(|c| *c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect());
            }
            let _ = MappingFreePropertyBag(&bag);
        }
        let _ = MappingFreeServices(services);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idiomas() {
        for (t, want) in [
            ("The weather is lovely today and we are going to the park", "en"),
            ("Mañana iremos al parque si no llueve por la tarde", "es"),
            ("Demain nous irons au parc s'il ne pleut pas dans l'après-midi", "fr"),
            ("Amanhã vamos ao parque se não chover à tarde, então traga o casaco", "pt"),
            ("Morgen gehen wir in den Park, wenn es nicht regnet", "de"),
            ("Завтра мы пойдём в парк, если не будет дождя", "ru"),
            ("明日雨が降らなければ公園に行きます", "ja"),
        ] {
            assert_eq!(detect(t).as_deref(), Some(want), "{t}");
        }
        assert_eq!(detect(""), None);
    }
}
