//! A small PDF writer: A4 pages, two standard fonts, text and boxes.

use super::report::{Line, Report, long, percent, tone};
use crate::config::settings;

const WIDTH: f64 = 595.0;
const HEIGHT: f64 = 842.0;
const MARGIN: f64 = 40.0;
const DARK: &str = "#111827";
const GREY: &str = "#6b7280";
/// Where the columns start: component, days, uptime, target, downtime, incidents.
const COLUMNS: [f64; 6] = [40.0, 170.0, 325.0, 385.0, 445.0, 515.0];

struct Pdf {
    pages: Vec<String>,
    /// From the top of the page.
    y: f64,
}

pub fn render(report: &Report) -> Vec<u8> {
    let mut pdf = Pdf {
        pages: vec![String::new()],
        y: 0.0,
    };
    pdf.fill(0.0, 0.0, WIDTH, 84.0, &settings().reports.accent);
    pdf.text(
        MARGIN,
        34.0,
        10.0,
        false,
        "#ffffff",
        &format!("{} · Uptime report", report.app),
    );
    pdf.text(MARGIN, 60.0, 20.0, true, "#ffffff", &report.month_english);

    let sla = match report.with_target {
        0 => "—".to_owned(),
        all => format!("{} / {all}", all - report.missed),
    };
    let numbers = [
        ("Average uptime", percent(report.average_uptime)),
        ("SLA met", sla),
        ("Incidents", report.incident_count.to_string()),
        ("Downtime", long(report.outage_minutes)),
    ];
    for (index, (label, value)) in numbers.iter().enumerate() {
        let x = MARGIN + index as f64 * 130.0;
        pdf.fill(x, 100.0, 122.0, 50.0, "#f3f4f6");
        pdf.text(x + 10.0, 117.0, 8.0, false, GREY, label);
        pdf.text(x + 10.0, 138.0, 15.0, true, DARK, value);
    }

    pdf.y = 180.0;
    header(&mut pdf);
    for group in report.components.chunk_by(|one, other| one.group == other.group) {
        pdf.room(40.0, header);
        pdf.text(MARGIN, pdf.y, 8.0, true, GREY, &group[0].group_english.to_uppercase());
        pdf.y += 16.0;
        for line in group {
            pdf.room(18.0, header);
            row(&mut pdf, line);
            pdf.y += 18.0;
        }
        pdf.y += 6.0;
    }

    pdf.room(60.0, |_| {});
    pdf.y += 14.0;
    pdf.text(MARGIN, pdf.y, 12.0, true, DARK, "Incidents");
    pdf.y += 18.0;
    if report.incidents.is_empty() {
        pdf.text(MARGIN, pdf.y, 9.0, false, GREY, "No incidents this month.");
    }
    for incident in &report.incidents {
        pdf.room(32.0, |_| {});
        let end = incident.resolved_at.as_deref().unwrap_or("ongoing");
        let when = format!("{} - {end} · {}", incident.started_at, incident.duration);
        let title = incident.title.as_deref().unwrap_or(incident.severity.words());
        pdf.text(MARGIN, pdf.y, 9.0, true, DARK, &incident.english);
        pdf.text(COLUMNS[1], pdf.y, 9.0, false, GREY, &when);
        pdf.text(MARGIN, pdf.y + 12.0, 9.0, false, DARK, &shortened(title, 105));
        pdf.y += 32.0;
    }

    let footer = format!(
        "Generated {}. Planned maintenance does not count against uptime.",
        report.generated_at
    );
    for page in 0..pdf.pages.len() {
        pdf.pages[page] += &text(MARGIN, HEIGHT - 24.0, 8.0, false, GREY, &footer);
    }

    pdf.finish()
}

fn header(pdf: &mut Pdf) {
    let names = ["Component", "Day by day", "Uptime", "Target", "Downtime", "Incidents"];
    for (x, name) in COLUMNS.into_iter().zip(names) {
        pdf.text(x, pdf.y, 8.0, true, GREY, name);
    }
    pdf.y += 18.0;
}

fn row(pdf: &mut Pdf, line: &Line) {
    let y = pdf.y;
    pdf.text(COLUMNS[0], y, 9.0, true, DARK, &shortened(&line.english, 24));
    for (index, day) in line.days.iter().enumerate() {
        let colour = match day.level {
            "ok" => "#22c55e",
            "degraded" => "#f59e0b",
            "partial" => "#f97316",
            "major" => "#dc2626",
            "maintenance" => "#2563eb",
            _ => "#e5e7eb",
        };
        pdf.fill(COLUMNS[1] + index as f64 * 4.6, y - 9.0, 3.6, 11.0, colour);
    }
    let colour = match tone(line.uptime, line.target) {
        "ok" => "#15803d",
        "warn" => "#b45309",
        "bad" => "#b91c1c",
        _ => GREY,
    };
    pdf.text(COLUMNS[2], y, 9.0, true, colour, &percent(line.uptime));
    pdf.text(COLUMNS[3], y, 9.0, false, DARK, &percent(line.target));
    pdf.text(COLUMNS[4], y, 9.0, false, DARK, &long(line.outage_minutes));
    pdf.text(COLUMNS[5], y, 9.0, false, DARK, &line.incidents.to_string());
}

impl Pdf {
    /// Starts a new page when less than `height` is left.
    fn room(&mut self, height: f64, header: impl Fn(&mut Self)) {
        if self.y + height > HEIGHT - 50.0 {
            self.pages.push(String::new());
            self.y = 50.0;
            header(self);
        }
    }

    fn text(&mut self, x: f64, y: f64, size: f64, is_bold: bool, colour: &str, value: &str) {
        self.add(&text(x, y, size, is_bold, colour, value));
    }

    fn fill(&mut self, x: f64, y: f64, width: f64, height: f64, colour: &str) {
        let (colour, bottom) = (rgb(colour), HEIGHT - y - height);
        self.add(&format!("{colour} rg {x:.1} {bottom:.1} {width:.1} {height:.1} re f\n"));
    }

    fn add(&mut self, commands: &str) {
        if let Some(page) = self.pages.last_mut() {
            page.push_str(commands);
        }
    }

    fn finish(self) -> Vec<u8> {
        // 1 is the catalog, 2 the list of pages, 3 and 4 the fonts, then two objects per page...
        let kids: Vec<_> = (0..self.pages.len())
            .map(|page| format!("{} 0 R", 5 + page * 2))
            .collect();
        let font =
            |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>");
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()),
            font("Helvetica"),
            font("Helvetica-Bold"),
        ];
        for (index, page) in self.pages.iter().enumerate() {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {WIDTH} {HEIGHT}] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> >>",
                6 + index * 2
            ));
            objects.push(format!("<< /Length {} >>\nstream\n{page}endstream", page.len()));
        }

        let mut file = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(file.len());
            file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let (start, count) = (file.len(), objects.len() + 1);
        file += &format!("xref\n0 {count}\n0000000000 65535 f \n");
        for offset in offsets {
            file += &format!("{offset:010} 00000 n \n");
        }
        file += &format!("trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");

        file.into_bytes()
    }
}

fn text(x: f64, y: f64, size: f64, is_bold: bool, colour: &str, value: &str) -> String {
    let (font, colour, bottom) = (if is_bold { "F2" } else { "F1" }, rgb(colour), HEIGHT - y);

    format!(
        "BT {colour} rg /{font} {size} Tf {x:.1} {bottom:.1} Td ({}) Tj ET\n",
        escaped(value)
    )
}

/// The characters of WinAnsi, as octal codes. Others, such as Arabic, become a question mark.
fn escaped(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '(' | ')' | '\\' => format!("\\{character}"),
            ' '..='~' => character.to_string(),
            '\u{a0}'..='\u{ff}' => format!("\\{:o}", u32::from(character)),
            '–' => "\\226".into(),
            '—' => "\\227".into(),
            '…' => "\\205".into(),
            _ => "?".into(),
        })
        .collect()
}

fn shortened(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        return text.to_owned();
    }

    format!("{}…", text.chars().take(length - 1).collect::<String>())
}

/// `#dc2626` as three numbers from 0 to 1. A wrong colour is black.
fn rgb(colour: &str) -> String {
    let number = u32::from_str_radix(colour.trim_start_matches('#'), 16).unwrap_or_default();
    let part = |shift: u32| f64::from((number >> shift) & 0xff) / 255.0;

    format!("{:.3} {:.3} {:.3}", part(16), part(8), part(0))
}

#[cfg(test)]
mod tests {
    use super::{Pdf, escaped, rgb};

    #[test]
    fn the_file_points_at_its_objects() {
        let mut pdf = Pdf {
            pages: vec![String::new()],
            y: 0.0,
        };
        pdf.text(40.0, 40.0, 9.0, false, "#ff0000", "Uptime (99%)");
        let file = String::from_utf8(pdf.finish()).unwrap();

        assert!(file.starts_with("%PDF-1.4"));
        let start: usize = file.lines().rev().nth(1).unwrap().parse().unwrap();
        assert!(file[start..].starts_with("xref"));
        for (index, line) in file[start..].lines().skip(3).take(6).enumerate() {
            let offset: usize = line[..10].parse().unwrap();
            assert!(file[offset..].starts_with(&format!("{} 0 obj", index + 1)));
        }
        assert_eq!(escaped("a(b) — é"), "a\\(b\\) \\227 \\351");
        assert_eq!(rgb("#ff0000"), "1.000 0.000 0.000");
    }
}
