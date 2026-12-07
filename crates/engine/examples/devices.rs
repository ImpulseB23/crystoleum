//! Lists the monitors and microphones the engine sees.

fn main() {
    for monitor in iterum_engine::monitors() {
        println!(
            "monitor {}: {:?} {}x{} primary={}",
            monitor.index, monitor.name, monitor.width, monitor.height, monitor.primary
        );
    }
    match iterum_engine::microphones() {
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
    println!("programs with sound: {:?}", iterum_engine::audio_programs());
    println!("10-bit codecs: {:?}", iterum_engine::ten_bit_codecs());
    for codec in iterum_engine::codecs() {
        println!(
            "{codec:?} encoder accepts: {:?}",
            iterum_engine::encoder_settings(codec)
        );
    }
}
