//! Búsqueda difusa: sin acentos ni mayúsculas, por comienzo de palabra, por iniciales y con alguna errata.

/// Texto listo para comparar.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Key {
    words: Vec<Vec<char>>,
    /// Todas las palabras juntas: "power point" encuentra "PowerPoint".
    joined: Vec<char>,
    /// Dónde empieza cada palabra dentro de `joined`.
    starts: Vec<usize>,
}
/// Minúscula sin acento. La ñ también se vuelve n: nadie debería fallar una búsqueda por el teclado que tiene.
fn fold(c: char, out: &mut Vec<char>) {
    for c in c.to_lowercase() {
        let plain = match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ą' | 'ă' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' | 'ė' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'ı' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ñ' | 'ń' | 'ň' => 'n',
            'ç' | 'ć' | 'č' => 'c',
            'ý' | 'ÿ' => 'y',
            'ś' | 'š' | 'ş' | 'ș' => 's',
            'ź' | 'ż' | 'ž' => 'z',
            'ł' => 'l',
            'ř' => 'r',
            'ť' | 'ț' | 'ţ' => 't',
            'ď' | 'đ' => 'd',
            'ğ' => 'g',
            'æ' => { out.push('a'); 'e' }
            'œ' => { out.push('o'); 'e' }
            'ß' => { out.push('s'); 's' }
            // Acentos sueltos, como los escribe macOS.
            '\u{300}'..='\u{36f}' => continue,
            c => c,
        };
        out.push(plain);
    }
}
pub(crate) fn folded(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    s.chars().for_each(|c| fold(c, &mut out));
    out.into_iter().collect()
}

impl Key {
    pub fn new(text: &str) -> Self {
        let mut words: Vec<Vec<char>> = Vec::new();
        let (mut word, mut before) = (Vec::new(), ' ');
        for c in text.chars().take(120) {
            // "PowerPoint" son dos palabras; "OBS" y "iTunes2" no se despedazan de más.
            if !word.is_empty() && c.is_uppercase() && before.is_lowercase() { words.push(std::mem::take(&mut word)); }
            if c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c) || matches!(c, '+' | '#') { fold(c, &mut word); }
            else if !word.is_empty() { words.push(std::mem::take(&mut word)); }
            before = c;
        }
        if !word.is_empty() { words.push(word); }
        let mut starts = Vec::with_capacity(words.len());
        let mut joined = Vec::new();
        for w in &words { starts.push(joined.len()); joined.extend(w); }
        Self { words, joined, starts }
    }
    pub fn is_empty(&self) -> bool { self.joined.is_empty() }

    /// Qué tan bien responde este nombre a lo escrito: 0 (nada) a 100 (idéntico).
    pub fn score(&self, query: &Key) -> f32 {
        let (q, name) = (&query.joined, &self.joined);
        if q.is_empty() || name.is_empty() { return 0.0; }
        // Entre dos que empiezan igual, el más corto se parece más.
        let extra = (name.len().saturating_sub(q.len()) as f32 / 8.0).min(5.0);
        if name == q { return 100.0; }
        if name.starts_with(q) { return 92.0 - extra; }
        // Cada palabra escrita empieza una distinta del nombre, en cualquier orden.
        if query.words.len() > 1 || q.len() > 1 {
            let mut used = vec![false; self.words.len()];
            let all = query.words.iter().all(|q| self.words.iter().zip(&mut used).any(|(w, used)| {
                let hit = !*used && w.starts_with(q);
                *used |= hit;
                hit
            }));
            if all { return 84.0 - extra; }
        } else if self.words.iter().any(|w| w.starts_with(q)) { return 70.0 - extra; }
        if let Some(skipped) = self.initials(q) { return 78.0 - 5.0 * skipped as f32 - extra; }
        if q.len() >= 3 && name.windows(q.len()).any(|w| w == q) { return 55.0 - extra; }
        let slips = match q.len() { 0..=3 => 0, 4..=7 => 1, _ => 2 };
        if slips > 0 {
            let best = self.starts.iter().filter(|s| name[**s] == q[0]).map(|s| slip(q, &name[*s..], slips)).min().unwrap_or(usize::MAX);
            if best <= slips { return 50.0 - 6.0 * best as f32 - extra; }
        }
        0.0
    }
    /// "vsc" y "vscode" en "Visual Studio Code": trozos del comienzo de palabras seguidas. Devuelve cuántas se saltó.
    fn initials(&self, q: &[char]) -> Option<usize> {
        if q.len() < 2 || q.len() > 24 { return None; }
        // costs[i]: lo mínimo que se ha saltado con q[..i] ya encontrado, al llegar a la palabra actual.
        let mut costs = vec![None; q.len() + 1];
        costs[0] = Some(0);
        let mut best = None;
        for word in &self.words {
            let mut next: Vec<Option<usize>> = costs.iter().map(|c| c.map(|c: usize| c + 1)).collect();
            for i in 0..q.len() {
                let Some(cost) = costs[i] else { continue };
                for (n, _) in word.iter().zip(&q[i..]).enumerate().take_while(|(_, (a, b))| a == b) {
                    let slot = &mut next[i + n + 1];
                    *slot = Some(slot.map_or(cost, |s: usize| s.min(cost)));
                }
            }
            if let Some(cost) = next[q.len()].take() { best = Some(best.map_or(cost, |b: usize| b.min(cost))); }
            costs = next;
        }
        best.filter(|b| *b <= 2)
    }
}
/// Erratas (letra de más, de menos, cambiada o dos invertidas) entre `q` y el comienzo de `name`.
fn slip(q: &[char], name: &[char], max: usize) -> usize {
    let name = &name[..name.len().min(q.len() + max)];
    let (mut before, mut row) = (Vec::new(), (0..=name.len()).collect::<Vec<_>>());
    for i in 1..=q.len() {
        let mut next = vec![i; name.len() + 1];
        for j in 1..=name.len() {
            next[j] = (row[j - 1] + usize::from(q[i - 1] != name[j - 1])).min(row[j] + 1).min(next[j - 1] + 1);
            if i > 1 && j > 1 && q[i - 1] == name[j - 2] && q[i - 2] == name[j - 1] { next[j] = next[j].min(before[j - 2] + 1); }
        }
        before = std::mem::replace(&mut row, next);
    }
    row.into_iter().min().unwrap_or(q.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn score(q: &str, name: &str) -> f32 { Key::new(name).score(&Key::new(q)) }

    #[test]
    fn encuentra() {
        for (q, name) in [
            ("word", "Word"), ("cafe", "Café Ñandú"), ("ñandu", "Café Nandú"), ("vsc", "Visual Studio Code"), ("vscode", "Visual Studio Code"), ("power point", "PowerPoint"),
            ("pp", "PowerPoint"), ("explorador arch", "Explorador de archivos"), ("arch expl", "Explorador de archivos"), ("chorme", "Google Chrome"), ("crome", "Google Chrome"),
            ("calculadra", "Calculadora"), ("obs", "OBS Studio (64bit)"), ("tudio", "OBS Studio"), ("c++", "Dev-C++"), ("g", "Google Chrome"), ("c", "Google Chrome"), ("微信", "微信"), ("cam", "Cámara"), ("ea", "Explorador de archivos"),
        ] { assert!(score(q, name) > 0.0, "{q} en {name}"); }
    }
    #[test]
    fn no_encuentra() {
        for (q, name) in [("", "Word"), ("word", ""), ("...", "Word"), ("xyz", "Word"), ("rome", "Word"), ("o", "Word"), ("or", "Word"), ("hrome", "Chat"), ("wrod excel", "Word"), ("abcd", "Calculadora"), ("mapa", "Paint")] {
            assert_eq!(score(q, name), 0.0, "{q} en {name}");
        }
    }
    #[test]
    fn ordena_como_se_espera() {
        let best = |q: &str, names: &[&str]| names.iter().copied().max_by(|a, b| score(q, a).total_cmp(&score(q, b))).unwrap().to_string();
        assert_eq!(best("word", &["WordPad", "Word", "Crossword"]), "Word");
        assert_eq!(best("no", &["Bloc de notas", "Notion", "Panorama"]), "Notion");
        assert_eq!(best("note", &["Notepad++", "OneNote"]), "Notepad++");
        assert_eq!(best("ps", &["Photoshop", "PowerShell", "Paint.NET Setup"]), "PowerShell");
        assert_eq!(best("edge", &["Microsoft Edge", "Edgy"]), "Microsoft Edge");
    }
    #[test]
    fn erratas() {
        let s = |a: &str, b: &str| slip(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>(), 2);
        assert_eq!((s("chorme", "chrome"), s("crome", "chrome"), s("chromme", "chrome"), s("chrone", "chromecast"), s("abc", "xyz")), (1, 1, 1, 1, 3));
    }
    #[test]
    fn dobla_letras() { assert_eq!(folded("ÁÉÍÓÚÜÑ Çß Ł e\u{301}"), "aeiouun css l e"); }
    #[test]
    fn texto_enorme() { assert_eq!(score(&"a".repeat(5000), &"b".repeat(5000)), 0.0); }
}
