#![no_main]

use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    // Parse whatever the input happens to be, then re-encode it: this reaches
    // the writers with models built from untrusted input.
    let model = match imodfile::read_binary(&mut Cursor::new(data)) {
        Ok(model) => model,
        Err(_) => match imodfile::read_ascii(&mut Cursor::new(data)) {
            Ok(model) => model,
            Err(_) => return,
        },
    };

    let mut binary = Vec::new();
    if imodfile::write_binary(&mut Cursor::new(&mut binary), &model).is_ok() {
        let _ = imodfile::read_binary(&mut Cursor::new(&binary));
    }

    let mut text = Vec::new();
    if imodfile::write_ascii(&mut text, &model).is_ok() {
        let _ = imodfile::read_ascii(&mut Cursor::new(&text));
    }
});
