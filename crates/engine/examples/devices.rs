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
    for codec in crystoleum_engine::codecs() {
        println!(
            "{codec:?} encoder accepts: {:?}",
            crystoleum_engine::encoder_settings(codec)
        );
    }
}
