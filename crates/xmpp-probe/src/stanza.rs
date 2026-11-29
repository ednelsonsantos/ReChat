// Copyright (c) 2026 Ednelson dos santos
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Separa o fluxo XML do stream em stanzas completas.
//!
//! Dentro de `<stream:stream>` cada filho de primeiro nível é uma stanza
//! (`<message>`, `<presence>`, `<iq>`) ou um elemento do stream
//! (`<stream:error>`, `<r>`/`<a>` do Stream Management...). Os bytes chegam
//! em pedaços arbitrários; este separador guarda o que sobrou e só devolve
//! elementos inteiros.
//!
//! Não é um parser XML completo (não valida nem resolve entidades): só conta a
//! profundidade das tags respeitando aspas, `<x/>`, comentários e instruções
//! `<? ?>`. Suficiente para o spike; o cliente final vai usar um parser de verdade.

/// O que o separador entrega.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// Um elemento de primeiro nível completo, como texto XML.
    Element(String),
    /// O servidor fechou o stream (`</stream:stream>`).
    StreamEnd,
}

#[derive(Debug, Default)]
pub struct Splitter {
    buf: String,
}

impl Splitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Acrescenta texto recebido do servidor.
    pub fn push(&mut self, data: &str) {
        self.buf.push_str(data);
    }

    /// Próximo item completo, se já houver um no buffer.
    pub fn next_item(&mut self) -> Option<Item> {
        // Espaços e texto solto entre stanzas (ex.: keepalive " ") são ignorados.
        let start = self.buf.find('<')?;
        let rest = &self.buf[start..];

        if rest.starts_with("</stream:stream") {
            let end = rest.find('>')?;
            self.buf.drain(..start + end + 1);
            return Some(Item::StreamEnd);
        }

        let len = element_len(rest)?;
        let element = rest[..len].to_string();
        self.buf.drain(..start + len);
        Some(Item::Element(element))
    }

    /// Bytes ainda não consumidos (para diagnóstico).
    pub fn pending(&self) -> &str {
        &self.buf
    }
}

/// Tamanho em bytes do primeiro elemento completo de `s` (que começa com '<'),
/// ou `None` se ele ainda não chegou inteiro.
fn element_len(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    loop {
        // Avança até a próxima tag.
        while i < bytes.len() && bytes[i] != b'<' {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let tag = &s[i..];
        if tag.starts_with("<!--") {
            i += tag.find("-->")? + 3;
            continue;
        }
        if tag.starts_with("<?") {
            i += tag.find("?>")? + 2;
            continue;
        }
        if tag.starts_with("<![CDATA[") {
            i += tag.find("]]>")? + 3;
            continue;
        }

        let end = tag_end(tag)?;
        let closing = tag.starts_with("</");
        let self_closing = !closing && tag[..end].ends_with('/');
        i += end + 1;

        if closing {
            depth = depth.checked_sub(1)?;
        } else if !self_closing {
            depth += 1;
        }
        if depth == 0 {
            return Some(i);
        }
    }
}

/// Posição do '>' que fecha a tag em `tag` (que começa com '<'), ignorando '>'
/// dentro de valores de atributo entre aspas.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in tag.bytes().enumerate().skip(1) {
        match (quote, b) {
            (None, b'\'' | b'"') => quote = Some(b),
            (Some(q), _) if b == q => quote = None,
            (None, b'>') => return Some(i),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(s: &mut Splitter) -> Vec<Item> {
        std::iter::from_fn(|| s.next_item()).collect()
    }

    #[test]
    fn splits_several_stanzas() {
        let mut s = Splitter::new();
        s.push(
            " <presence from='a@b/c'/><message from='x' type='chat'><body>oi</body></message>\
             <iq type='get' id='1'><ping xmlns='urn:xmpp:ping'/></iq>",
        );
        assert_eq!(
            all(&mut s),
            vec![
                Item::Element("<presence from='a@b/c'/>".into()),
                Item::Element("<message from='x' type='chat'><body>oi</body></message>".into()),
                Item::Element("<iq type='get' id='1'><ping xmlns='urn:xmpp:ping'/></iq>".into()),
            ]
        );
        assert_eq!(s.pending(), "");
    }

    #[test]
    fn waits_for_pieces() {
        let full = "<message from='x'><body>a &gt; b</body><x xmlns='y'/></message>";
        let mut s = Splitter::new();
        for (i, ch) in full.char_indices() {
            // Um caractere por vez: nada sai antes do fim.
            assert_eq!(s.next_item(), None, "saiu cedo demais no byte {i}");
            s.push(&ch.to_string());
        }
        assert_eq!(s.next_item(), Some(Item::Element(full.into())));
    }

    #[test]
    fn quotes_comments_and_nesting() {
        let mut s = Splitter::new();
        s.push("<message a='1>2' b=\"</message>\"><!-- </message> --><body><b>x</b></body></message><r xmlns='urn:xmpp:sm:3'/>");
        let items = all(&mut s);
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], Item::Element(e) if e.ends_with("</body></message>")));
        assert_eq!(items[1], Item::Element("<r xmlns='urn:xmpp:sm:3'/>".into()));
    }

    #[test]
    fn stream_end_and_utf8() {
        let mut s = Splitter::new();
        s.push("<message><body>olá, ação ✓</body></message></stream:stream>");
        assert_eq!(
            all(&mut s),
            vec![
                Item::Element("<message><body>olá, ação ✓</body></message>".into()),
                Item::StreamEnd
            ]
        );
    }
}
