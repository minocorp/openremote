const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OBJECT_IDENTIFIER: u8 = 0x06;
const EXPLICIT_VERSION: u8 = 0xa0;
const FIELDS_BEFORE_PUBLIC_KEY: usize = 4;

pub(crate) const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
pub(crate) const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
pub(crate) const RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PublicKeyInfo<'a> {
    pub(crate) algorithm: &'a [u8],
    pub(crate) parameter: Option<&'a [u8]>,
    pub(crate) key: &'a [u8],
}

pub(crate) fn certificate_spki(certificate: &[u8]) -> Option<&[u8]> {
    let tbs = Reader(only(certificate, SEQUENCE)?.content).take(SEQUENCE)?;
    let mut fields = Reader(tbs.content);
    if fields.peek() == Some(EXPLICIT_VERSION) {
        fields.element()?;
    }
    fields.take(INTEGER)?;
    for _ in 0..FIELDS_BEFORE_PUBLIC_KEY {
        fields.take(SEQUENCE)?;
    }
    let spki = fields.take(SEQUENCE)?;
    public_key_info(spki.whole)?;
    Some(spki.whole)
}

pub(crate) fn public_key_info(spki: &[u8]) -> Option<PublicKeyInfo<'_>> {
    let mut fields = Reader(only(spki, SEQUENCE)?.content);
    let mut algorithm = Reader(fields.take(SEQUENCE)?.content);
    let bits = fields.take(BIT_STRING)?.content;
    fields.is_empty().then_some(())?;
    let (&unused_bits, key) = bits.split_first()?;
    (unused_bits == 0).then_some(())?;
    Some(PublicKeyInfo {
        algorithm: algorithm.take(OBJECT_IDENTIFIER)?.content,
        parameter: algorithm
            .take(OBJECT_IDENTIFIER)
            .map(|parameter| parameter.content),
        key,
    })
}

fn only(input: &[u8], tag: u8) -> Option<Element<'_>> {
    let mut reader = Reader(input);
    let element = reader.take(tag)?;
    reader.is_empty().then_some(element)
}

#[derive(Debug, Clone, Copy)]
struct Element<'a> {
    tag: u8,
    content: &'a [u8],
    whole: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn peek(&self) -> Option<u8> {
        self.0.first().copied()
    }

    fn take(&mut self, tag: u8) -> Option<Element<'a>> {
        let mut ahead = *self;
        let element = ahead.element().filter(|element| element.tag == tag)?;
        *self = ahead;
        Some(element)
    }

    fn element(&mut self) -> Option<Element<'a>> {
        let input = self.0;
        let (&tag, after_tag) = input.split_first()?;
        let (length, after_length) = length(after_tag)?;
        let (content, rest) = after_length.split_at_checked(length)?;
        let (whole, _) = input.split_at_checked(input.len() - rest.len())?;
        self.0 = rest;
        Some(Element { tag, content, whole })
    }
}

fn length(input: &[u8]) -> Option<(usize, &[u8])> {
    let (&first, rest) = input.split_first()?;
    if first < 0x80 {
        return Some((usize::from(first), rest));
    }
    let count = usize::from(first & 0x7f);
    if count == 0 || count > 4 {
        return None;
    }
    let (digits, rest) = rest.split_at_checked(count)?;
    let length = digits
        .iter()
        .fold(0, |length, &digit| (length << 8) | usize::from(digit));
    Some((length, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    const P256_SPKI_PREFIX: [u8; 26] = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86,
        0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
    ];

    fn p256_spki() -> Vec<u8> {
        let mut spki = P256_SPKI_PREFIX.to_vec();
        spki.push(0x04);
        spki.extend([7; 64]);
        spki
    }

    #[test]
    fn a_p256_public_key_info_yields_its_algorithm_curve_and_point() {
        let spki = p256_spki();

        let info = public_key_info(&spki).unwrap();

        assert_eq!(info.algorithm, EC_PUBLIC_KEY);
        assert_eq!(info.parameter, Some(P256));
        assert_eq!(info.key.len(), 65);
    }

    #[test]
    fn truncated_or_padded_public_key_infos_are_rejected() {
        let spki = p256_spki();
        let mut padded = spki.clone();
        padded.push(0);

        assert_eq!(public_key_info(&spki[..spki.len() - 1]), None);
        assert_eq!(public_key_info(&padded), None);
        assert_eq!(public_key_info(&[]), None);
    }

    #[test]
    fn a_bit_string_with_unused_bits_is_rejected() {
        let mut spki = p256_spki();
        spki[25] = 1;

        assert_eq!(public_key_info(&spki), None);
    }

    #[test]
    fn lengths_use_the_short_and_long_definite_forms_only() {
        assert_eq!(length(&[0x05, 9]), Some((5, &[9][..])));
        assert_eq!(length(&[0x81, 0xc8]), Some((200, &[][..])));
        assert_eq!(length(&[0x82, 0x01, 0x22]), Some((290, &[][..])));
        assert_eq!(length(&[0x80]), None);
        assert_eq!(length(&[0x85, 1, 1, 1, 1, 1]), None);
        assert_eq!(length(&[0x82, 0x01]), None);
    }

    #[test]
    fn an_element_longer_than_its_input_is_rejected() {
        assert!(Reader(&[0x30, 0x05, 0x00]).element().is_none());
    }

    #[test]
    fn garbage_is_not_a_certificate() {
        for garbage in [
            &b""[..],
            b"not a certificate",
            &[0x30, 0x00],
            &[0x30, 0x02, 0x30, 0x00],
        ] {
            assert_eq!(certificate_spki(garbage), None, "{garbage:?}");
        }
    }
}
