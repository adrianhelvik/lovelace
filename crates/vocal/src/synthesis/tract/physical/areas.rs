//! Area functions for a 16 cm tract. The twelve positions run from just
//! above the folds to the lips. These are acoustic fits, not measured anatomy.

pub(super) const POINTS: usize = 12;
pub(super) type Shape = [f32; POINTS];

fn widths(areas: [u16; POINTS]) -> Shape {
    areas.map(|area| f32::from(area).sqrt() * 0.1)
}

/// In a coda the tongue body retracts while the tip stays in contact.
pub(super) fn dark_l() -> Shape {
    widths([184, 50, 315, 115, 61, 111, 69, 318, 462, 81, 56, 53])
}

/// A less tightly rounded /oʊ/ before a nasal. As the palate lowers in
/// “home”, the lips approach closure from a wider vowel.
pub(super) fn nasal_o() -> Shape {
    widths([78, 81, 96, 67, 40, 48, 92, 197, 294, 390, 409, 138])
}

/// A singer can open or round the sustained part of a vowel without
/// changing the destination of a diphthong. These targets were
/// fitted to aggregate spectra of VocalSet scales and arpeggios.
#[rustfmt::skip]
pub(super) fn sung(symbol: char) -> Option<Shape> {
    let areas = match symbol {
        'i' =>             [ 80,  56, 144, 459, 451, 306, 156,  73,  37,  55,  159, 283],
        'e' | 'A' =>       [ 64,  87, 129, 265, 241, 170, 133, 136, 123, 160,  345, 452],
        'a' | 'I' | 'W' => [ 67,  67, 183, 221, 115,  93, 126, 250, 592, 974, 1051, 473],
        'ɑ' =>             [ 94,  75, 189, 109,  57,  74, 131, 302, 689, 896, 1098, 574],
        'o' | 'O' =>       [153,  80, 207,  99,  51,  39,  65, 144, 337, 473,  731, 144],
        'u' =>             [195, 115, 298, 332, 173, 100,  84,  86, 100, 158,  143,  23],
        _ => return None,
    };
    Some(widths(areas))
}

// Cross-sectional areas in mm². Interpolate in sqrt(area) so a narrow
// passage opens at a finite speed as the tongue moves away from the palate.
#[rustfmt::skip]
pub(super) fn target(symbol: char, end: bool) -> Option<Shape> {
    let sound = match (symbol, end) {
        ('A', true) => 'i',
        ('O', true) => 'u',
        (_, true) => super::super::diphthong(symbol).1,
        _ => symbol,
    };
    let areas: [u16; POINTS] = match sound {
        'i' => [  57,   64,  213,  717,  476,  259,  141,   63,   29,   36,  111,  263],
        'ɪ' => [  60,   90,  225,  357,  354,  197,  110,   76,   69,   95,  206,  295],
        'e' => [  59,  131,  160,  323,  340,  172,   93,   84,   84,  117,  383,  619],
        'ɛ' => [  65,   94,  146,  173,  156,  124,  107,  106,  138,  312,  744,  616],
        'æ' => [  63,   51,   74,  129,  160,  172,  181,  242,  314,  368,  788,  983],
        'a' => [  61,   47,   80,  134,  167,  176,  209,  279,  392,  539,  893,  971],
        'ɑ' => [  74,   54,   84,   53,   50,  109,  238,  458,  827,  953,1078,  593],
        'ɒ' => [ 131,   95,  176,   75,   44,   57,   72,  174,  468,  838,1077,  344],
        'ɔ' => [  79,   51,  107,   70,   63,   90,  131,  279,  567,  552,  694,  219],
        'o' => [ 144,   99,  198,  109,   55,   46,   45,  112,  279,  451,  495,  101],
        'ʊ' => [  95,   92,  265,  301,  228,  134,   81,   86,  148,  195,  172,   50],
        'u' => [ 215,   97,  320,  420,  251,  129,   87,   69,   68,  115,  130,   23],
        'ʌ' => [  86,  114,  177,  108,   62,   68,  116,  190,  310,  574,1079,  889],
        'ə' => [  90,  124,  273,  408,  380,  230,  181,  171,  166,  191,  214,  214],
        'ɜ' => [ 132,  108,  116,  109,  187,  307,  243,  127,  120,  212,  423,  301],
        'ɚ' => [ 100,   65,   93,   92,  165,  247,  146,   88,  100,  187,  358,  117],
        'A' => [  56,   62,  100,  337,  350,  211,  109,   69,   64,  135,  575,1079],
        'I' => [  66,   46,   88,   76,   79,  117,  169,  246,  388,  618,1077,1077],
        'O' => [ 144,   86,  172,  105,   68,   43,   74,  140,  340,  521,  571,   94],
        'W' => [  67,   37,   65,   79,   93,  147,  239,  369,  478,  504,  866,  933],
        'Y' => [ 140,   85,  149,   86,   60,   66,  108,  275,  597,  633,  508,  101],
        'ɹ' => [ 259,   57,   88,  107,  253,  444,  158,   98,   60,  174,  572,   17],
        'l' => [ 184,   88,  208,  330,  302,  228,  166,  180,  104,   54,   50,   53],
        'w' => [ 251,   52,  376,  235,  285,  147,   41,   49,   91,  945,  581,   12],
        'j' => [  83,   67,  204,  453,  488,  440,  155,   60,   22,   26,   96,  119],
        _ => return None,
    };
    Some(widths(areas))
}
