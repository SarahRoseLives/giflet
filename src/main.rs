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

    // 1. RUN 'SLOP'
    let slop_output = Command::new("slop")
        .arg("-f")
        .arg("%w %h %x %y")
        .output()
        .expect("Failed to execute slop. Is it installed?");

    if !slop_output.status.success() {
        println!("Selection cancelled.");
        return;
    }

    let output_str = str::from_utf8(&slop_output.stdout).unwrap().trim();
    let parts: Vec<&str> = output_str.split_whitespace().collect();
    let (w, h, x, y) = (parts[0], parts[1], parts[2], parts[3]);

    println!("Recording {}x{} at {},{}", w, h, x, y);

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

    // 3. START FFMPEG
    let filename = "output.gif";
    let _ = fs::remove_file(filename); // Clean up old file

    let video_size = format!("{}x{}", w, h);
    let offset = format!(":0.0+{},{}", x, y);

    let mut child = Command::new("ffmpeg")
        .arg("-f").arg("x11grab")
        .arg("-framerate").arg("15")
        .arg("-video_size").arg(&video_size)
        .arg("-i").arg(&offset)
        .arg(filename)
        .arg("-y")
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("Failed to start ffmpeg");

    println!("Recording active! Press 'Esc' to finish.");

    // 4. MAIN LOOP
    while is_recording.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(100));
        if let Ok(Some(_)) = child.try_wait() {
            println!("FFmpeg stopped early.");
            break;
        }
    }

    // 5. STOP RECORDING
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(b"q");
    }
    let _ = child.wait();

    // 6. GET FILE SIZE
    let metadata = fs::metadata(filename).expect("Failed to read file metadata");
    let size_bytes = metadata.len();
    let size_mb = size_bytes as f64 / (1024.0 * 1024.0);
    let size_kb = size_bytes as f64 / 1024.0;

    // Format string (e.g., "1.25 MB" or "800 KB")
    let size_str = if size_mb >= 1.0 {
        format!("{:.2} MB", size_mb)
    } else {
        format!("{:.0} KB", size_kb)
    };

    // 7. COPY TO CLIPBOARD
    println!("Copying to clipboard...");
    let abs_path = fs::canonicalize(filename).unwrap();
    let uri = format!("file://{}\n", abs_path.to_string_lossy());

    let mut xclip = Command::new("xclip")
        .arg("-selection").arg("clipboard")
        .arg("-t").arg("text/uri-list")
        .stdin(Stdio::piped())
        .spawn()
        .expect("Failed to start xclip");

    if let Some(mut stdin) = xclip.stdin.take() {
        let _ = stdin.write_all(uri.as_bytes());
    }
    let _ = xclip.wait();

    // 8. SEND NOTIFICATION
    let _ = Notification::new()
        .summary("Giflet Recorded")
        .body(&format!("Copied to clipboard! ({})", size_str))
        .icon("video-x-generic") // Standard Linux icon name
        .show();

    println!("Done! ({})", size_str);
}