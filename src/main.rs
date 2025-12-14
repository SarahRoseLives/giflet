use notify_rust::Notification;
use rdev::{listen, EventType, Key};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::str;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn main() {
    println!("Select a region on your screen...");

    // 1. SELECTION (slop)
    let slop_output = Command::new("slop")
        .arg("-f")
        .arg("%w %h %x %y")
        .output()
        .expect("Failed to execute slop.");

    if !slop_output.status.success() {
        println!("Selection cancelled.");
        return;
    }

    let output_str = str::from_utf8(&slop_output.stdout).unwrap().trim();
    let parts: Vec<&str> = output_str.split_whitespace().collect();
    let (w, h, x, y) = (parts[0], parts[1], parts[2], parts[3]);

    println!("Recording {}x{} at {},{}...", w, h, x, y);

    // 2. SETUP ESC LISTENER
    let is_recording = Arc::new(AtomicBool::new(true));
    let is_recording_listener = is_recording.clone();

    thread::spawn(move || {
        if let Err(error) = listen(move |event| {
            if let EventType::KeyPress(Key::Escape) = event.event_type {
                println!("\nEsc detected! Stopping...");
                is_recording_listener.store(false, Ordering::SeqCst);
            }
        }) {
            eprintln!("Error in key listener: {:?}", error);
        }
    });

    // 3. START RECORDING (Step 1: Record to MP4)
    // We use MP4 (x264) because it's fast to write and handles 'kills' better than GIF.
    let temp_file = "temp_recording.mp4";
    let final_file = "output.gif";

    // Clean up old files
    let _ = fs::remove_file(temp_file);
    let _ = fs::remove_file(final_file);

    let video_size = format!("{}x{}", w, h);
    let offset = format!(":0.0+{},{}", x, y);

    let mut child = Command::new("ffmpeg")
        .arg("-f").arg("x11grab")
        .arg("-framerate").arg("30") // We can record at 30fps now (smoother source)
        .arg("-video_size").arg(&video_size)
        .arg("-i").arg(&offset)
        .arg("-preset").arg("ultrafast") // Low CPU usage during capture
        .arg(temp_file)
        .arg("-y")
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("Failed to start ffmpeg recorder");

    println!("Recording active! Press 'Esc' to finish.");

    // 4. WAIT FOR STOP
    while is_recording.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
        if let Ok(Some(_)) = child.try_wait() {
            println!("Recording stopped early.");
            break;
        }
    }

    // Stop recording cleanly
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(b"q");
    }
    let _ = child.wait();

    // 5. COMPRESS & CONVERT (Step 2: MP4 -> GIF)
    println!("Compressing to optimized GIF...");

    // This complex filter generates a custom color palette for the video
    // [0:v] split [a][b];  -> Split video into two streams
    // [a] palettegen [p];  -> Stream A generates the color palette [p]
    // [b][p] paletteuse    -> Stream B uses palette [p] to render the GIF
    let filter = "[0:v] fps=15,split [a][b];[a] palettegen [p];[b][p] paletteuse";

    let convert_status = Command::new("ffmpeg")
        .arg("-i").arg(temp_file)
        .arg("-filter_complex").arg(filter)
        .arg(final_file)
        .arg("-y")
        .stderr(Stdio::null()) // Hide the conversion log
        .status()
        .expect("Failed to execute compression step");

    if !convert_status.success() {
        eprintln!("Compression failed!");
        return;
    }

    // Cleanup temp file
    let _ = fs::remove_file(temp_file);

    // 6. GET SIZE & FORMAT NOTIFICATION
    let metadata = fs::metadata(final_file).unwrap();
    let size_mb = metadata.len() as f64 / (1024.0 * 1024.0);
    let size_str = format!("{:.2} MB", size_mb);

    // 7. COPY TO CLIPBOARD
    println!("Copying to clipboard...");
    let abs_path = fs::canonicalize(final_file).unwrap();
    let uri = format!("file://{}\n", abs_path.to_string_lossy());

    let mut xclip = Command::new("xclip")
        .arg("-selection").arg("clipboard")
        .arg("-t").arg("text/uri-list")
        .stdin(Stdio::piped())
        .spawn()
        .expect("Failed to run xclip");

    if let Some(mut stdin) = xclip.stdin.take() {
        let _ = stdin.write_all(uri.as_bytes());
    }
    let _ = xclip.wait();

    // 8. NOTIFY
    let _ = Notification::new()
        .summary("Giflet Compressed")
        .body(&format!("Ready! Size: {}", size_str))
        .icon("video-x-generic")
        .show();

    println!("Done! ({})", size_str);
}