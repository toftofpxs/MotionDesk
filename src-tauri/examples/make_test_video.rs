//! Génère une vidéo de test (mire animée FFmpeg `testsrc2`) via l'encodeur intégré à libmpv.
//!
//!   cargo run --example make_test_video -- <sortie.mp4> [largeur] [hauteur] [secondes] [testsrc2|gradients] [i/s]

use std::ffi::{c_char, CString};

use motiondesk_lib::video::ffi;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: make_test_video <sortie.mp4> [w] [h] [s]");
    let w: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(1920);
    let h: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(1080);
    let secs: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(8);

    let lib = ffi::lib().expect("libmpv");
    let c = |s: &str| CString::new(s).unwrap();
    unsafe {
        let h_ = (lib.create)();
        for (k, v) in [
            ("config", "no"),
            ("terminal", "yes"),
            ("msg-level", "all=warn"),
            ("o", out.as_str()),
            ("ovc", "libx264"),
            ("ovcopts", "preset=veryfast,crf=23,pix_fmt=yuv420p"),
            ("idle", "no"),
        ] {
            let (k, v) = (c(k), c(v));
            assert!((lib.set_option_string)(h_, k.as_ptr(), v.as_ptr()) >= 0, "option {k:?}");
        }
        assert!((lib.initialize)(h_) >= 0);
        // 5e argument : source lavfi ; 6e : cadence.
        let rate: u32 = std::env::args().nth(6).and_then(|v| v.parse().ok()).unwrap_or(30);
        let url = match std::env::args().nth(5).as_deref() {
            Some("gradients") => c(&format!(
                "av://lavfi:gradients=size={w}x{h}:rate={rate}:duration={secs}:speed=0.015:n=5:type=radial"
            )),
            _ => c(&format!("av://lavfi:testsrc2=size={w}x{h}:rate={rate}:duration={secs}")),
        };
        let cmd = c("loadfile");
        let mut argv: [*const c_char; 3] = [cmd.as_ptr(), url.as_ptr(), std::ptr::null()];
        assert!((lib.command)(h_, argv.as_mut_ptr()) >= 0);
        loop {
            let ev = &*(lib.wait_event)(h_, -1.0);
            if ev.event_id == ffi::MPV_EVENT_SHUTDOWN || ev.event_id == ffi::MPV_EVENT_END_FILE {
                break;
            }
        }
        (lib.terminate_destroy)(h_);
    }
    println!("écrit : {out}");
}
