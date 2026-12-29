/// `bytes` mixed with a stream that begins at `seed`; mixed once more they are as before. The build
/// script shares this. It keeps a text from being read out of the program's file at a glance, and
/// is no encryption: the program holds the seed too.
pub fn mix(seed: u64, bytes: &[u8]) -> Vec<u8> {
    let mut state = seed;
    let mut stream = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut word = state;
        word = (word ^ (word >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (word >> 56) as u8
    };
    bytes.iter().map(|byte| byte ^ stream()).collect()
}
