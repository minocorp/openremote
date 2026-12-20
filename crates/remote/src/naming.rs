use proc_macro2::Ident;
use quote::format_ident;

pub(crate) fn module_name(trait_ident: &Ident) -> Ident {
    format_ident!("{}_remote", snake_case(&trait_ident.to_string()))
}

pub(crate) fn variant_name(method: &Ident) -> Ident {
    format_ident!("{}", upper_camel_case(&method.to_string()))
}

fn snake_case(camel: &str) -> String {
    let characters: Vec<char> = camel.trim_start_matches("r#").chars().collect();
    let mut snake = String::with_capacity(characters.len() + 4);
    for (index, &character) in characters.iter().enumerate() {
        if character.is_uppercase() && index > 0 && starts_word(&characters, index) {
            snake.push('_');
        }
        snake.extend(character.to_lowercase());
    }
    snake
}

fn starts_word(characters: &[char], index: usize) -> bool {
    let previous = characters[index - 1];
    let next_is_lower = characters.get(index + 1).is_some_and(|next| next.is_lowercase());
    previous.is_lowercase() || previous.is_ascii_digit() || (previous.is_uppercase() && next_is_lower)
}

fn upper_camel_case(snake: &str) -> String {
    snake
        .trim_start_matches("r#")
        .split('_')
        .filter(|word| !word.is_empty())
        .flat_map(|word| {
            let mut characters = word.chars();
            characters
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(characters)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trait_names_become_snake_case_modules_with_a_remote_suffix() {
        let cases = [
            ("StreamBackend", "stream_backend_remote"),
            ("ClipboardProvider", "clipboard_provider_remote"),
            ("Sink", "sink_remote"),
            ("HTTPServer", "http_server_remote"),
            ("Mp4Muxer", "mp4_muxer_remote"),
        ];
        for (trait_name, module) in cases {
            assert_eq!(
                module_name(&format_ident!("{trait_name}")),
                module,
                "{trait_name}"
            );
        }
    }

    #[test]
    fn method_names_become_upper_camel_case_variants() {
        let cases = [
            ("caps", "Caps"),
            ("set_bitrate", "SetBitrate"),
            ("type_text", "TypeText"),
            ("r#type", "Type"),
        ];
        for (method, variant) in cases {
            let ident: Ident = syn::parse_str(method).unwrap();
            assert_eq!(variant_name(&ident), variant, "{method}");
        }
    }
}
