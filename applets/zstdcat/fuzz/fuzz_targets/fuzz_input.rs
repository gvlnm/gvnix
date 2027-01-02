#![no_main]
// G9: broken packed data. The first byte says how: the rest as it is, after a good magic number,
// or a good file with bytes of it changed. The window is limited: a header may ask for more
// than 2 GiB.
use libfuzzer_sys::fuzz_target;

/// `hello\n`, packed.
const HELLO: [u8; 19] = [
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x31, 0x00, 0x00, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x0a, 0x53,
    0x88, 0xbd, 0x91,
];

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let input = match first % 4 {
        0 => rest.to_vec(),
        1 => [&HELLO[..4], rest].concat(),
        // a frame that is no data comes first
        2 => [
            &[0x50, 0x2a, 0x4d, 0x18, 2, 0, 0, 0, 7, 7],
            &HELLO[..4],
            rest,
        ]
        .concat(),
        _ => {
            let mut f = [HELLO, HELLO].concat();
            for c in rest.chunks_exact(2) {
                let at = usize::from(c[0]) % f.len();
                f[at] ^= c[1];
            }
            f
        }
    };
    let args: &[&str] = match first / 4 % 3 {
        0 => &["-M8M"],
        1 => &["-M8M", "--no-pass-through", "-v"],
        _ => &["-M8M", "-f"],
    };
    let _ = gvnix_applet_api::testing::run::<applet_zstdcat::Zstdcat>(args, &input);
});
