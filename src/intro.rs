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
use unicode_width::UnicodeWidthChar;

const INTRO_FRAMES: u32 = 60;
const INTRO_FRAME_DELAY: Duration = Duration::from_millis(100);

fn border_line(width: usize, top: bool) -> String {
    if width < 2 {
        return " ".repeat(width);
    }
    let horizontal = "━".repeat(width - 2);
    if top {
        format!("╭{horizontal}╮")
    } else {
        format!("╰{horizontal}╯")
    }
}

fn centered(line: &str, width: usize) -> String {
    let mut fitted = String::new();
    let mut used = 0;
    for ch in line.chars() {
        let next = ch.width().unwrap_or(0);
        if used + next > width {
            break;
        }
        fitted.push(ch);
        used += next;
    }
    let remaining = width.saturating_sub(used);
    format!(
        "{}{}{}",
        " ".repeat(remaining / 2),
        fitted,
        " ".repeat(remaining - remaining / 2)
    )
}

/// Runs the six-second NIXLEK animation centered in the current terminal.
pub fn play() -> bool {
    let mut stdout = io::stdout();
    let (terminal_width, terminal_height) = terminal::size().unwrap_or((80, 24));
    let width = usize::from(terminal_width.max(1));
    let height = usize::from(terminal_height.max(1));

    if execute!(
        stdout,
        EnterAlternateScreen,
        cursor::Hide,
        SetBackgroundColor(Color::Rgb { r: 8, g: 8, b: 16 }),
        Clear(ClearType::All)
    )
    .is_err()
    {
        return false;
    }

    let panel_width = width.min(72);
    let top = border_line(panel_width, true);
    let bottom = border_line(panel_width, false);
    let logo = [
        "███╗   ██╗██╗██╗  ██╗██╗     ███████╗██╗  ██╗",
        "████╗  ██║██║╚██╗██╔╝██║     ██╔════╝██║ ██╔╝",
        "██╔██╗ ██║██║ ╚███╔╝ ██║     █████╗  █████╔╝",
        "██║╚██╗██║██║ ██╔██╗ ██║     ██╔══╝  ██╔═██╗",
        "██║ ╚████║██║██╔╝ ██╗███████╗███████╗██║  ██╗",
    ];

    let mut succeeded = true;
    for frame in 0..INTRO_FRAMES {
        let progress = ((frame + 1) * 100 / INTRO_FRAMES) as usize;
        let bar_width = width.saturating_sub(20).min(42).max(8);
        let filled = bar_width * progress / 100;
        let bar = format!(
            "⟦{}{}⟧ {:>3}%",
            "▰".repeat(filled),
            "▱".repeat(bar_width.saturating_sub(filled)),
            progress
        );
        let pulse = (frame % 20) as u8;
        let accent = if pulse < 10 {
            Color::Rgb {
                r: 155,
                g: 75 + pulse * 12,
                b: 255,
            }
        } else {
            Color::Rgb {
                r: 65,
                g: 185 + (pulse - 10) * 6,
                b: 255,
            }
        };
        let spinner = ["◒", "◐", "◓", "◑"][frame as usize % 4];
        let status = match frame / 12 {
            0 => "IGNITING THE NIXLEK EXPERIENCE",
            1 => "CALIBRATING THE CINEMATIC INTERFACE",
            2 => "SYNCHRONIZING PROVIDER SYSTEMS",
            3 => "PREPARING YOUR DISCOVERY DECK",
            _ => "ALL SYSTEMS READY",
        };
        let scan = match frame % 6 {
            0 => "✦  ·  ·  ·  ·  ·  ·  ·  ·  ·  ·  ✦",
            1 => "·  ✦  ·  ·  ·  ·  ·  ·  ·  ✦  ·",
            2 => "·  ·  ✦  ·  ·  ·  ·  ·  ✦  ·  ·",
            3 => "·  ·  ·  ✦  ·  ·  ·  ✦  ·  ·  ·",
            4 => "·  ·  ·  ·  ✦  ·  ✦  ·  ·  ·  ·",
            _ => "·  ·  ·  ·  ·  ✦  ·  ·  ·  ·  ·",
        };

        let mut lines = Vec::new();
        lines.push(top.clone());
        lines.push(centered(
            "N I X L E K   /   CINEMATIC TERMINAL",
            panel_width,
        ));
        lines.push(centered(scan, panel_width));
        lines.push(String::new());
        for logo_line in logo {
            lines.push(centered(logo_line, panel_width));
        }
        lines.push(String::new());
        lines.push(centered("BUILT FOR PERFORMANCE", panel_width));
        lines.push(centered(&format!("{spinner}  {status}"), panel_width));
        lines.push(centered(&bar, panel_width));
        lines.push(centered(
            "MOVIEBOX  •  DISCOVER  •  STREAM  •  ENJOY",
            panel_width,
        ));
        lines.push(bottom.clone());

        let scene_height = lines.len();
        let start_y = height.saturating_sub(scene_height) / 2;
        let start_x = width.saturating_sub(panel_width) / 2;

        if queue!(
            stdout,
            SetBackgroundColor(Color::Rgb { r: 8, g: 8, b: 16 }),
            Clear(ClearType::All),
            SetForegroundColor(accent)
        )
        .is_err()
        {
            succeeded = false;
            break;
        }

        for (index, line) in lines.iter().enumerate() {
            let y = start_y.saturating_add(index);
            if y >= height {
                break;
            }
            if queue!(
                stdout,
                cursor::MoveTo(start_x as u16, y as u16),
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
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn intro_is_a_six_second_centered_full_terminal_animation() {
        assert_eq!(INTRO_FRAMES, 60);
        assert_eq!(INTRO_FRAME_DELAY * INTRO_FRAMES, Duration::from_secs(6));
    }

    #[test]
    fn intro_borders_fit_even_the_narrowest_terminals() {
        for width in [0, 1, 2, 3, 12, 72] {
            assert_eq!(
                UnicodeWidthStr::width(border_line(width, true).as_str()),
                width
            );
            assert_eq!(
                UnicodeWidthStr::width(border_line(width, false).as_str()),
                width
            );
        }
    }

    #[test]
    fn centered_text_fits_small_and_large_terminals() {
        for width in [1, 12, 40, 80, 160] {
            let line = centered("NIXLEK • BUILT FOR PERFORMANCE", width);
            assert!(UnicodeWidthStr::width(line.as_str()) <= width);
        }
    }
}
