use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug, Clone, Default)]
#[command(name = "murmur", about = "murmur - Speech to Text")]
pub struct CliArgs {
    /// Start with the main window hidden
    #[arg(long)]
    pub start_hidden: bool,

    /// Disable the system tray icon
    #[arg(long)]
    pub no_tray: bool,

    /// Toggle transcription on/off (sent to running instance)
    #[arg(long)]
    pub toggle_transcription: bool,

    /// Toggle transcription with post-processing on/off (sent to running instance)
    #[arg(long)]
    pub toggle_post_process: bool,

    /// Show the recording bar for a few seconds without recording, to check
    /// how it looks and where it sits (sent to running instance)
    #[arg(long)]
    pub preview_overlay: bool,

    /// Show the "Turn into a prompt" choice with sample text, without
    /// recording (sent to running instance)
    #[arg(long)]
    pub preview_prompt_chip: bool,

    /// Open the menu bar dropdown without taking the keyboard, for silent
    /// screenshots (sent to running instance)
    #[arg(long)]
    pub show_menu_panel: bool,

    /// Close the menu bar dropdown (sent to running instance)
    #[arg(long)]
    pub hide_menu_panel: bool,

    /// Flip "Show in Dock" as the dropdown's switch does, for silent tests
    /// (sent to running instance)
    #[arg(long)]
    pub toggle_dock: bool,

    /// Open the menu bar dropdown and press its "Update App" row, for silent
    /// screenshots of the update states (sent to running instance)
    #[arg(long)]
    pub menu_panel_update: bool,

    /// Cancel the current operation (sent to running instance)
    #[arg(long)]
    pub cancel: bool,

    /// Enable debug mode with verbose logging
    #[arg(long)]
    pub debug: bool,

    /// Transcribe this WAV (16 kHz mono) headlessly and exit. Runs the same
    /// batch transcription path as the app — no mic, no silence removal, no
    /// download (the model must already be installed). Long audio is still
    /// chunked at pauses, as in the app.
    #[arg(short = 'f', long, value_name = "WAV")]
    pub transcribe_file: Option<PathBuf>,

    /// Model id to load for --transcribe-file (default: the selected model).
    #[arg(long)]
    pub model: Option<String>,

    /// Hard-select the compute device for --transcribe-file by its registry
    /// index (see --list-devices). Omit to use the persisted accelerator
    /// setting. transcribe-cpp (whisper-family) models only.
    #[arg(long, value_name = "N")]
    pub device_index: Option<usize>,

    /// List the transcribe-cpp compute devices (with indices) and exit.
    #[arg(long)]
    pub list_devices: bool,

    /// List the available models (with ids) and exit. Pass an id to --model.
    /// Honors --json for machine-readable output.
    #[arg(long)]
    pub list_models: bool,

    /// Repeat the transcription N times (best_ms reports the fastest run).
    #[arg(long, value_name = "N")]
    pub repeat: Option<usize>,

    /// With --transcribe-file: feed the WAV through the live (while-recording)
    /// decode at N times real time, as the app does while someone talks, then
    /// time what is left after "stop". Skips the batch run.
    #[arg(long, value_name = "N")]
    pub live_speed: Option<f64>,

    /// With --transcribe-file: also turn the text into a prompt ("Turn into a
    /// prompt", the online AI then the on-device model) and time it.
    #[arg(long)]
    pub prompt: bool,

    /// Emit --transcribe-file results as JSON.
    #[arg(long)]
    pub json: bool,
}
