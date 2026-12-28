use std::{
    io::{self, Write},
    thread,
    time::Duration,
};

use crossterm::{
    cursor, execute, queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};

const INTRO_FRAMES: u32 = 100;
const INTRO_FRAME_DELAY: Duration = Duration::from_millis(100);

const STARTUP_STAGES: [&str; 10] = [
    "BOOTSTRAPPING NIXLEK RUNTIME",
    "LOADING CORE APPLICATION MODULES",
    "INITIALIZING TERMINAL RENDERER",
    "CONNECTING PROVIDER SERVICES",
    "PREPARING MOVIEBOX SOURCE ENGINE",
    "INITIALIZING MULTI-SOURCE DOWNLOAD WORKER",
    "CHECKING MEDIA PLAYER INTEGRATION",
    "LOADING USER CONFIGURATION",
    "SYNCHRONIZING DISCOVERY INTERFACE",
    "FINALIZING STARTUP SEQUENCE",
];

fn fit_line(value: &str, width: usize) -> String {
    let mut output = value.chars().take(width).collect::<String>();
    let used = output.chars().count();
    output.push_str(&" ".repeat(width.saturating_sub(used)));
    output
}

fn code_line(index: usize, frame: u32, width: usize) -> String {
    let phase = (frame as usize / 3 + index * 7) % 26;
    let body = match index % 8 {
        0 => format!("  fn initialize_module_{index}() -> Result<(), RuntimeError> {{"),
        1 => format!("      let service = ProviderService::connect(); // node_{phase:02}"),
        2 => format!(
            "      runtime.load_component(\"module_{:02}\").await?;",
            (phase + index) % 32
        ),
        3 => format!(
            "      download_engine.register_worker(SourcePool::new({}));",
            3 + phase % 5
        ),
        4 => format!("      renderer.set_palette(ColorProfile::DynamicRgb);"),
        5 => format!("      cache.synchronize(CachePolicy::SafeResume);"),
        6 => format!(
            "      status::report(StartupState::Stage({}));",
            (frame / 10) % 10 + 1
        ),
        _ => "      // NIXLEK :: BUILT FOR PERFORMANCE".to_string(),
    };
    fit_line(&body, width)
}

/// Runs a full-terminal, ten-second animated NIXLEK startup sequence.
pub fn play() -> bool {
    let mut stdout = io::stdout();
    let (terminal_width, terminal_height) = terminal::size().unwrap_or((80, 24));
    let width = usize::from(terminal_width.max(1));
    let height = usize::from(terminal_height.max(1));

    if execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide,
        SetBackgroundColor(Color::Rgb { r: 5, g: 7, b: 16 }),
        Clear(ClearType::All)
    )
    .is_err()
    {
        return false;
    }

    let mut succeeded = true;
    for frame in 0..INTRO_FRAMES {
        let progress = ((frame + 1) * 100 / INTRO_FRAMES) as usize;
        let stage_index =
            ((frame as usize) * STARTUP_STAGES.len() / INTRO_FRAMES as usize)
                .min(STARTUP_STAGES.len() - 1);
        let bar_width = width.saturating_sub(18).min(44).max(4);
        let filled = bar_width * progress / 100;
        let bar = format!(
            "[{}{}] {:>3}%",
            "=".repeat(filled),
            ">".repeat(bar_width.saturating_sub(filled)),
            progress
        );
        let hue = (frame * 5 % 255) as u8;
        let accent = Color::Rgb {
            r: 70_u8.saturating_add(hue / 2),
            g: 110_u8.saturating_add(hue / 3),
            b: 255_u8.saturating_sub(hue / 4),
        };
        let dim = Color::Rgb {
            r: 75,
            g: 91,
            b: 125,
        };
        let bright = Color::Rgb {
            r: 215,
            g: 226,
            b: 255,
        };
        let log_rows = height.saturating_sub(8);
        let visible_logs = log_rows.min(12);

        if queue!(
            stdout,
            SetBackgroundColor(Color::Rgb { r: 5, g: 7, b: 16 }),
            Clear(ClearType::All),
            SetForegroundColor(dim)
        )
        .is_err()
        {
            succeeded = false;
            break;
        }

        for row in 0..height {
            let line = if row == 0 {
                fit_line(" NIXLEK // SYSTEM BOOT  ::  MOVIEBOX TERMINAL", width)
            } else if row == 2 {
                fit_line(
                    " [ runtime ] [ providers ] [ download-engine ] [ interface ] [ media ]",
                    width,
                )
            } else if row >= 4 && row < 4 + visible_logs {
                code_line(row - 4 + frame as usize / 2, frame, width)
            } else if row == height.saturating_sub(4) {
                fit_line(&format!(" > {}", STARTUP_STAGES[stage_index]), width)
            } else if row == height.saturating_sub(3) {
                fit_line(&format!("   {}", bar), width)
            } else if row == height.saturating_sub(2) {
                fit_line(
                    "   SYSTEM CHECKS  ::  MODULES  OK  |  SERVICES  READY  |  UI  LOADING",
                    width,
                )
            } else {
                let tick = (frame as usize + row * 11) % width.max(1);
                let mut background = vec![' '; width];
                if width > 0 {
                    background[tick] = if (row + frame as usize) % 2 == 0 {
                        '>'
                    } else {
                        '_'
                    };
                }
                background.into_iter().collect()
            };

            let color = if row == 0 || row == height.saturating_sub(4) {
                accent
            } else if row == height.saturating_sub(3) {
                bright
            } else if row >= 4 && row < 4 + visible_logs {
                if (row + frame as usize) % 4 == 0 {
                    accent
                } else {
                    dim
                }
            } else {
                dim
            };
            if queue!(
                stdout,
                cursor::MoveTo(0, row as u16),
                SetForegroundColor(color),
                Print(line)
            )
            .is_err()
            {
                succeeded = false;
                break;
            }
        }

        if !succeeded || queue!(stdout, ResetColor).is_err() || stdout.flush().is_err() {
            succeeded = false;
            break;
        }
        thread::sleep(INTRO_FRAME_DELAY);
    }

    let _ = execute!(
        stdout,
        ResetColor,
        SetBackgroundColor(Color::Reset),
        cursor::Show,
        LeaveAlternateScreen
    );
    succeeded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intro_is_a_ten_second_full_terminal_animation() {
        assert_eq!(INTRO_FRAMES, 100);
        assert_eq!(INTRO_FRAME_DELAY * INTRO_FRAMES, Duration::from_secs(10));
    }

    #[test]
    fn startup_stages_cover_the_full_sequence() {
        assert_eq!(STARTUP_STAGES.len(), 10);
        assert_eq!(STARTUP_STAGES[0], "BOOTSTRAPPING NIXLEK RUNTIME");
        assert_eq!(STARTUP_STAGES[9], "FINALIZING STARTUP SEQUENCE");
    }

    #[test]
    fn fitted_lines_never_exceed_the_requested_width() {
        for width in [0, 1, 12, 40, 80, 160] {
            assert_eq!(
                fit_line("NIXLEK • BUILT FOR PERFORMANCE", width)
                    .chars()
                    .count(),
                width
            );
        }
    }
}
