//! Drives the window through a list of steps and saves pictures of it, for checking the program:
//! LIFSCOPE_DEMO="until open; series 0; view 1; shot a.png; quit"
//! LIFSCOPE_SETTINGS names a file to use instead of the settings of this computer's user.
//! `tour <folder>` shows every series of the opened files and saves its picture and curves there.
use crate::app::App;
use eframe::egui;

pub struct Demo {
    steps: std::collections::VecDeque<String>,
    until: std::time::Instant,
    shot: Option<String>,
    start: std::time::Instant,
}

impl Demo {
    pub fn from_env() -> Option<Demo> {
        let text = std::env::var("LIFSCOPE_DEMO").ok()?;
        let now = std::time::Instant::now();
        Some(Demo { steps: text.split(';').map(|s| s.trim().into()).filter(|s: &String| !s.is_empty()).collect(), until: now, shot: None, start: now })
    }

    /// One frame; true once every step is done.
    pub fn run(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        ctx.request_repaint();
        if let Some(path) = &self.shot {
            let image = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
            let Some(image) = image else { return false };
            let [w, h] = image.size;
            crate::export::save_picture(image.pixels.iter().flat_map(|c| c.to_array()).collect(), w, h, None, path.as_ref()).unwrap();
            self.shot = None;
        }
        if std::time::Instant::now() < self.until {
            return false;
        }
        let Some(step) = self.steps.pop_front() else { return true };
        let (word, rest) = step.split_once(' ').unwrap_or((&step, ""));
        match word {
            "wait" => self.until = std::time::Instant::now() + std::time::Duration::from_secs_f32(rest.parse().unwrap()),
            "shot" => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                self.shot = Some(rest.into());
            }
            "mark" => self.start = std::time::Instant::now(),
            // once everything of the series in view is there
            "until" if !app.demo_ready() && self.start.elapsed().as_secs() < 60 => self.steps.push_front(step.clone()),
            "until" if !app.demo_ready() => println!("{rest} NOT READY after 60 s"),
            "until" => println!("{rest} {:.0} ms", self.start.elapsed().as_secs_f32() * 1e3),
            "clock" => println!("{rest} {}", std::time::UNIX_EPOCH.elapsed().unwrap().as_millis()),
            // private memory; pages of the mapped file belong to the system's cache
            "memory" => {
                let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
                let of = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
                println!("{rest} {} private, {} with mapped files", of("RssAnon:"), of("VmRSS:"));
            }
            "time" => println!("{rest} {:.0} ms", self.start.elapsed().as_secs_f32() * 1e3),
            "tour" => {
                let names = app.demo_series();
                std::fs::write(format!("{rest}/series.tsv"), names.iter().enumerate().map(|(i, n)| format!("{i}\t{n}\n")).collect::<String>()).unwrap();
                for i in (0..names.len()).rev() {
                    for step in [format!("shot {rest}/{i}.png"), format!("curves {rest}/{i}.csv"), "wait 0.3".into(), format!("until series {i}"), format!("series {i}"), "mark".into()] {
                        self.steps.push_front(step);
                    }
                }
            }
            "quit" => std::process::exit(0),
            _ => app.demo_step(word, rest, ctx),
        }
        false
    }
}
