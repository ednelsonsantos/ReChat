//! Emojis que o Windows 10 Mobile 1703 não desenha.
//!
//! A fonte de emoji do aparelho (Segoe UI Emoji do 1703) vai até o Unicode 9
//! (2016). Um emoji mais novo, como 🥰 (Unicode 11), aparece como dois
//! quadrados (um por metade do par UTF-16). Na hora de mostrar, os mais usados
//! viram um parecido que o aparelho tem. A mensagem guardada e a enviada
//! continuam com o original.

/// Emoji novo → um parecido do Unicode 9 ou anterior.
const FALLBACK: &[(char, &str)] = &[
    // Rostos (Unicode 10 a 14)
    ('\u{1F970}', "\u{1F60D}"), // 🥰 → 😍
    ('\u{1F929}', "\u{1F60D}"), // 🤩 → 😍
    ('\u{1F973}', "\u{1F389}"), // 🥳 → 🎉
    ('\u{1F97A}', "\u{1F622}"), // 🥺 → 😢
    ('\u{1F979}', "\u{1F622}"), // 🥹 → 😢
    ('\u{1F972}', "\u{1F605}"), // 🥲 → 😅
    ('\u{1F92A}', "\u{1F61C}"), // 🤪 → 😜
    ('\u{1F928}', "\u{1F914}"), // 🤨 → 🤔
    ('\u{1F9D0}', "\u{1F914}"), // 🧐 → 🤔
    ('\u{1F92D}', "\u{1F60A}"), // 🤭 → 😊
    ('\u{1F92B}', "\u{1F910}"), // 🤫 → 🤐
    ('\u{1F92C}', "\u{1F621}"), // 🤬 → 😡
    ('\u{1F92F}', "\u{1F631}"), // 🤯 → 😱
    ('\u{1F92E}', "\u{1F922}"), // 🤮 → 🤢
    ('\u{1F975}', "\u{1F613}"), // 🥵 → 😓
    ('\u{1F976}', "\u{1F62C}"), // 🥶 → 😬
    ('\u{1F974}', "\u{1F635}"), // 🥴 → 😵
    ('\u{1F971}', "\u{1F62A}"), // 🥱 → 😪
    ('\u{1F978}', "\u{1F60E}"), // 🥸 → 😎
    ('\u{1FAE0}', "\u{1F605}"), // 🫠 → 😅
    ('\u{1FAE1}', "\u{1F642}"), // 🫡 → 🙂
    ('\u{1FAE2}', "\u{1F62E}"), // 🫢 → 😮
    ('\u{1FAE3}', "\u{1F648}"), // 🫣 → 🙈
    ('\u{1FAE4}', "\u{1F615}"), // 🫤 → 😕
    ('\u{1FAE5}', "\u{1F636}"), // 🫥 → 😶
    ('\u{1FAE8}', "\u{1F635}"), // 🫨 → 😵
    // Mãos e gestos
    ('\u{1F90C}', "\u{1F44C}"), // 🤌 → 👌
    ('\u{1F90F}', "\u{1F44C}"), // 🤏 → 👌
    ('\u{1F91F}', "\u{1F918}"), // 🤟 → 🤘
    ('\u{1FAF6}', "\u{2764}"),  // 🫶 → ❤
    ('\u{1FAF0}', "\u{2764}"),  // 🫰 → ❤
    ('\u{1FAF5}', "\u{1F449}"), // 🫵 → 👉
    ('\u{1FAC2}', "\u{1F917}"), // 🫂 → 🤗
    // Corações coloridos novos
    ('\u{1F9E1}', "\u{2764}"), // 🧡
    ('\u{1F90D}', "\u{2764}"), // 🤍
    ('\u{1F90E}', "\u{2764}"), // 🤎
    ('\u{1FA77}', "\u{2764}"), // 🩷
    ('\u{1FA75}', "\u{2764}"), // 🩵
    ('\u{1FA76}', "\u{2764}"), // 🩶
    // Outros comuns
    ('\u{1F9E0}', "\u{1F4A1}"), // 🧠 → 💡
    ('\u{1F9F8}', "\u{1F43B}"), // 🧸 → 🐻
    ('\u{1F9C1}', "\u{1F370}"), // 🧁 → 🍰
];

/// O parecido para `c`, se `c` for um emoji novo da tabela.
pub fn fallback(c: char) -> Option<&'static str> {
    if (c as u32) < 0x1F900 {
        return None; // caminho rápido: quase todo texto
    }
    FALLBACK.iter().find(|(new, _)| *new == c).map(|(_, old)| *old)
}

/// Texto com os emojis novos da tabela trocados.
pub fn displayable(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(|c| fallback(c).is_some()) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match fallback(c) {
            Some(old) => out.push_str(old),
            None => out.push(c),
        }
    }
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn troca_emoji_novo() {
        assert_eq!(super::displayable("oi 🥰!"), "oi 😍!");
        assert_eq!(super::displayable("🫶🏽"), "❤🏽");
    }

    #[test]
    fn deixa_o_resto() {
        assert_eq!(super::displayable("olá 😀 ação"), "olá 😀 ação");
        assert!(matches!(super::displayable("texto comum"), std::borrow::Cow::Borrowed(_)));
    }
}
