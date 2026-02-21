use sysinfo::{System};
use std::io::Write;

fn main() {
    let mut sys = System::new_all();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let total_mem = sys.total_memory();
    let used_mem = sys.used_memory();
    let cpu_load = sys.global_cpu_usage();
    
    let log_line = format!(
        "RAM: {}/{} MB ({:.2}%), CPU: {:.2}%\n",
        used_mem / 1024 / 1024,
        total_mem / 1024 / 1024,
        (used_mem as f32 / total_mem as f32) * 100.0,
        cpu_load
    );
    println!("Simulated Log: {}", log_line);
    
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("aging_test.log") 
    {
        let _ = file.write_all(log_line.as_bytes());
        println!("Successfully wrote to aging_test.log");
    } else {
        println!("Failed to write to aging_test.log");
    }
}
