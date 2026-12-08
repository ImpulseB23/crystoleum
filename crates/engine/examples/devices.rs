//! Lists the monitors and microphones the engine sees.

fn main() {
    for monitor in crystoleum_engine::monitors() {
        println!(
            "monitor {}: {:?} {}x{} primary={}",
            monitor.index, monitor.name, monitor.width, monitor.height, monitor.primary
        );
    }
    match crystoleum_engine::microphones() {
        Ok(list) => {
            for mic in list {
                println!(
                    "microphone: {} default={} id={}",
                    mic.name, mic.default, mic.id
                );
            }
        }
        Err(e) => println!("microphones failed: {e}"),
    }
    println!(
        "programs with sound: {:?}",
        crystoleum_engine::audio_programs()
    );
    println!("10-bit codecs: {:?}", crystoleum_engine::ten_bit_codecs());
    println!(
        "full colour codecs: {:?}",
        crystoleum_engine::full_chroma_codecs()
    );
    for codec in crystoleum_engine::codecs() {
        println!(
            "{codec:?} encoder accepts: {:?}",
            crystoleum_engine::encoder_settings(codec)
        );
        // 244: H.264 High 4:4:4. 6 and 7: HEVC Main 4:4:4 in 8 and 10 bits.
        for profile in [None, Some(244), Some(6), Some(7)] {
            println!(
                "{codec:?} profile {profile:?} takes: {:?}",
                crystoleum_engine::encoder_inputs(codec, profile)
            );
        }
    }
}
