//! Usage reports as Excel (.xlsx) and PDF files.

use std::path::Path;

use anyhow::Result;
use rust_xlsxwriter::{Format, Workbook};

use crate::format::bytes;
use crate::model::{Bucket, TimelinePoint, UsageRow};
use crate::timeutil::{period_label, secs_to_naive};

pub struct Report {
    pub title: String,
    /// e.g. "1 Dec – 31 Dec 2025"
    pub period_label: String,
    pub generated: String,
    /// Busiest first.
    pub rows: Vec<UsageRow>,
    /// Usage over time with a label per bar ("Mon 3", "14:00", ...).
    pub timeline: Vec<(String, TimelinePoint)>,
}

impl Report {
    pub fn totals(&self) -> UsageRow {
        let mut t = UsageRow { name: "Total".into(), ..Default::default() };
        for r in &self.rows {
            t.internet_down += r.internet_down;
            t.internet_up += r.internet_up;
            t.lan_down += r.lan_down;
            t.lan_up += r.lan_up;
        }
        t
    }
}

/// A sensible chart resolution for a period.
pub fn auto_bucket(from: i64, to: i64) -> Bucket {
    let span = to - from;
    if span <= 2 * 86400 {
        Bucket::Hour
    } else if span <= 92 * 86400 {
        Bucket::Day
    } else {
        Bucket::Month
    }
}

pub fn bucket_label(start: i64, bucket: Bucket) -> String {
    let n = secs_to_naive(start);
    match bucket {
        Bucket::Minute => n.format("%H:%M").to_string(),
        Bucket::Hour => n.format("%d %b %H:00").to_string(),
        Bucket::Day => n.format("%a %d %b").to_string(),
        Bucket::Month => n.format("%b %Y").to_string(),
    }
}

/// Builds a report for `[from, to)` (local seconds).
pub fn build(
    title: &str,
    from: i64,
    to: i64,
    rows: Vec<UsageRow>,
    timeline: Vec<TimelinePoint>,
    bucket: Bucket,
) -> Report {
    Report {
        title: title.to_string(),
        period_label: period_label(from, to),
        generated: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        rows,
        timeline: timeline.into_iter().map(|p| (bucket_label(p.start, bucket), p)).collect(),
    }
}

const MB: f64 = 1024.0 * 1024.0;

pub fn write_xlsx(r: &Report, path: &Path) -> Result<()> {
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold();
    let title = Format::new().set_bold().set_font_size(16);
    let mb = Format::new().set_num_format("#,##0.00");
    let mb_bold = Format::new().set_bold().set_num_format("#,##0.00");

    {
        let ws = wb.add_worksheet();
        ws.set_name("Apps")?;
        ws.write_string_with_format(0, 0, &r.title, &title)?;
        ws.write_string(1, 0, format!("Period: {}", r.period_label))?;
        ws.write_string(2, 0, format!("Generated: {}", r.generated))?;
        let headers = [
            "App",
            "Internet download (MB)",
            "Internet upload (MB)",
            "Internet total (MB)",
            "LAN download (MB)",
            "LAN upload (MB)",
            "Path",
        ];
        for (c, h) in headers.iter().enumerate() {
            ws.write_string_with_format(4, c as u16, *h, &bold)?;
        }
        let mut row = 5u32;
        let write_row = |ws: &mut rust_xlsxwriter::Worksheet, row: u32, u: &UsageRow, f: &Format| -> Result<()> {
            ws.write_number_with_format(row, 1, u.internet_down as f64 / MB, f)?;
            ws.write_number_with_format(row, 2, u.internet_up as f64 / MB, f)?;
            ws.write_number_with_format(row, 3, u.internet_total() as f64 / MB, f)?;
            ws.write_number_with_format(row, 4, u.lan_down as f64 / MB, f)?;
            ws.write_number_with_format(row, 5, u.lan_up as f64 / MB, f)?;
            Ok(())
        };
        for u in &r.rows {
            ws.write_string(row, 0, &u.name)?;
            write_row(ws, row, u, &mb)?;
            ws.write_string(row, 6, &u.path)?;
            row += 1;
        }
        let t = r.totals();
        ws.write_string_with_format(row, 0, "Total", &bold)?;
        write_row(ws, row, &t, &mb_bold)?;
        ws.set_column_width(0, 34)?;
        for c in 1..=5 {
            ws.set_column_width(c, 20)?;
        }
        ws.set_column_width(6, 60)?;
        ws.set_freeze_panes(5, 1)?;
    }

    if !r.timeline.is_empty() {
        let ws = wb.add_worksheet();
        ws.set_name("Over time")?;
        let headers = ["Time", "Internet download (MB)", "Internet upload (MB)", "LAN download (MB)", "LAN upload (MB)"];
        for (c, h) in headers.iter().enumerate() {
            ws.write_string_with_format(0, c as u16, *h, &bold)?;
        }
        for (i, (label, p)) in r.timeline.iter().enumerate() {
            let row = i as u32 + 1;
            ws.write_string(row, 0, label)?;
            ws.write_number_with_format(row, 1, p.internet_down as f64 / MB, &mb)?;
            ws.write_number_with_format(row, 2, p.internet_up as f64 / MB, &mb)?;
            ws.write_number_with_format(row, 3, p.lan_down as f64 / MB, &mb)?;
            ws.write_number_with_format(row, 4, p.lan_up as f64 / MB, &mb)?;
        }
        ws.set_column_width(0, 22)?;
        for c in 1..=4 {
            ws.set_column_width(c, 22)?;
        }
    }

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    wb.save(path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// PDF: a small hand-written writer (Helvetica, A4) so no large dependency is needed.
// ---------------------------------------------------------------------------

const PAGE_W: f64 = 595.0;
const PAGE_H: f64 = 842.0;
const MARGIN: f64 = 40.0;

/// Encodes text as a PDF string literal in WinAnsi (Latin-1 subset).
fn pdf_text(s: &str) -> String {
    let mut out = String::from("(");
    for ch in s.chars() {
        match ch {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            ' '..='~' => out.push(ch),
            '–' => out.push_str("\\226"),
            '—' => out.push_str("\\227"),
            '•' => out.push_str("\\225"),
            c if (c as u32) >= 0xA0 && (c as u32) <= 0xFF => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

/// Approximate Helvetica text width (good enough to right-align numbers).
fn text_width(s: &str, size: f64) -> f64 {
    let em: f64 = s
        .chars()
        .map(|c| match c {
            '0'..='9' => 0.556,
            '.' | ',' | ' ' | ':' | 'i' | 'l' | 'I' | 'j' | 't' | 'f' => 0.278,
            'm' | 'w' | 'M' | 'W' => 0.833,
            'A'..='Z' => 0.667,
            _ => 0.52,
        })
        .sum();
    em * size
}

fn truncate(s: &str, max_width: f64, size: f64) -> String {
    if text_width(s, size) <= max_width {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        if text_width(&out, size) + text_width("...", size) + 6.0 > max_width {
            break;
        }
        out.push(ch);
    }
    out.push_str("...");
    out
}

struct Page {
    ops: String,
}

impl Page {
    fn new() -> Self {
        Self { ops: String::new() }
    }
    fn text(&mut self, x: f64, y: f64, size: f64, bold: bool, s: &str) {
        let font = if bold { "F2" } else { "F1" };
        self.ops
            .push_str(&format!("BT /{} {} Tf {:.2} {:.2} Td {} Tj ET\n", font, size, x, y, pdf_text(s)));
    }
    fn text_right(&mut self, right: f64, y: f64, size: f64, bold: bool, s: &str) {
        let w = text_width(s, size);
        self.text(right - w, y, size, bold, s);
    }
    fn color(&mut self, r: f64, g: f64, b: f64) {
        self.ops.push_str(&format!("{:.3} {:.3} {:.3} rg\n", r, g, b));
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.ops.push_str(&format!("{:.2} {:.2} {:.2} {:.2} re f\n", x, y, w, h));
    }
    fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) {
        self.ops
            .push_str(&format!("0.6 0.6 0.6 RG 0.5 w {:.2} {:.2} m {:.2} {:.2} l S\n", x1, y1, x2, y2));
    }
}

fn draw_chart(p: &mut Page, r: &Report, top: f64, height: f64) {
    let points = &r.timeline;
    let max = points
        .iter()
        .map(|(_, t)| t.internet_down + t.internet_up)
        .max()
        .unwrap_or(0)
        .max(1);
    let left = MARGIN + 50.0;
    let width = PAGE_W - MARGIN - left;
    let bottom = top - height;
    p.color(0.2, 0.2, 0.2);
    p.text(MARGIN, top + 6.0, 10.0, true, "Internet usage over time");
    p.color(0.45, 0.45, 0.45);
    p.text_right(left - 6.0, top - 8.0, 7.0, false, &bytes(max));
    p.text_right(left - 6.0, bottom, 7.0, false, "0");
    p.line(left, bottom, left + width, bottom);
    let n = points.len().max(1) as f64;
    let slot = width / n;
    let bar = (slot * 0.7).max(0.5);
    for (i, (_, t)) in points.iter().enumerate() {
        let x = left + i as f64 * slot + (slot - bar) / 2.0;
        let h_down = t.internet_down as f64 / max as f64 * (height - 12.0);
        let h_up = t.internet_up as f64 / max as f64 * (height - 12.0);
        p.color(0.16, 0.52, 0.89);
        p.rect(x, bottom, bar, h_down);
        p.color(0.96, 0.58, 0.18);
        p.rect(x, bottom + h_down, bar, h_up);
    }
    if let (Some(first), Some(last)) = (points.first(), points.last()) {
        p.color(0.45, 0.45, 0.45);
        p.text(left, bottom - 11.0, 7.0, false, &first.0);
        p.text_right(left + width, bottom - 11.0, 7.0, false, &last.0);
    }
    // legend
    p.color(0.16, 0.52, 0.89);
    p.rect(PAGE_W - MARGIN - 150.0, top + 6.0, 8.0, 8.0);
    p.color(0.96, 0.58, 0.18);
    p.rect(PAGE_W - MARGIN - 75.0, top + 6.0, 8.0, 8.0);
    p.color(0.3, 0.3, 0.3);
    p.text(PAGE_W - MARGIN - 138.0, top + 6.5, 8.0, false, "Download");
    p.text(PAGE_W - MARGIN - 63.0, top + 6.5, 8.0, false, "Upload");
}

pub fn write_pdf(r: &Report, path: &Path) -> Result<()> {
    let cols: [(&str, f64); 5] = [
        ("Internet down", 300.0),
        ("Internet up", 370.0),
        ("LAN down", 440.0),
        ("LAN up", 500.0),
        ("Total", PAGE_W - MARGIN),
    ];
    let row_h = 15.0;
    let mut pages: Vec<Page> = Vec::new();
    let mut p = Page::new();

    // Header
    p.color(0.1, 0.1, 0.1);
    p.text(MARGIN, PAGE_H - 60.0, 20.0, true, &r.title);
    p.color(0.4, 0.4, 0.4);
    p.text(MARGIN, PAGE_H - 78.0, 10.0, false, &format!("Period: {}", r.period_label));
    p.text(MARGIN, PAGE_H - 92.0, 10.0, false, &format!("Generated: {}", r.generated));

    let t = r.totals();
    let mut y = PAGE_H - 125.0;
    let boxes = [
        ("Internet download", bytes(t.internet_down)),
        ("Internet upload", bytes(t.internet_up)),
        ("Internet total", bytes(t.internet_total())),
        ("LAN total", bytes(t.lan_down + t.lan_up)),
    ];
    let bw = (PAGE_W - 2.0 * MARGIN - 30.0) / 4.0;
    for (i, (label, value)) in boxes.iter().enumerate() {
        let x = MARGIN + i as f64 * (bw + 10.0);
        p.color(0.95, 0.96, 0.98);
        p.rect(x, y - 18.0, bw, 42.0);
        p.color(0.4, 0.4, 0.4);
        p.text(x + 8.0, y + 10.0, 8.0, false, label);
        p.color(0.1, 0.1, 0.1);
        p.text(x + 8.0, y - 8.0, 13.0, true, value);
    }
    y -= 50.0;

    if !r.timeline.is_empty() {
        draw_chart(&mut p, r, y - 10.0, 140.0);
        y -= 185.0;
    }

    let header = |p: &mut Page, y: f64| {
        p.color(0.1, 0.1, 0.1);
        p.text(MARGIN, y, 9.0, true, "App");
        for (h, right) in cols {
            p.text_right(right, y, 9.0, true, h);
        }
        p.line(MARGIN, y - 4.0, PAGE_W - MARGIN, y - 4.0);
    };
    header(&mut p, y);
    y -= row_h + 2.0;

    let mut rows: Vec<&UsageRow> = r.rows.iter().collect();
    rows.push(&t);
    let last = rows.len() - 1;
    for (i, u) in rows.into_iter().enumerate() {
        if y < MARGIN + 20.0 {
            pages.push(std::mem::replace(&mut p, Page::new()));
            y = PAGE_H - MARGIN - 10.0;
            header(&mut p, y);
            y -= row_h + 2.0;
        }
        let is_total = i == last;
        if i % 2 == 1 && !is_total {
            p.color(0.965, 0.97, 0.98);
            p.rect(MARGIN, y - 4.0, PAGE_W - 2.0 * MARGIN, row_h);
        }
        if is_total {
            p.line(MARGIN, y + row_h - 4.0, PAGE_W - MARGIN, y + row_h - 4.0);
        }
        p.color(0.12, 0.12, 0.12);
        p.text(MARGIN, y, 9.0, is_total, &truncate(&u.name, 210.0, 9.0));
        let vals = [u.internet_down, u.internet_up, u.lan_down, u.lan_up, u.total()];
        for ((_, right), v) in cols.iter().zip(vals) {
            p.text_right(*right, y, 9.0, is_total, &bytes(v));
        }
        y -= row_h;
    }

    // Breakdown over time (by hour for a day, by day for a month).
    if !r.timeline.is_empty() {
        let tcols: [(&str, f64); 4] = [
            ("Internet down", 330.0),
            ("Internet up", 410.0),
            ("Internet total", 490.0),
            ("LAN", PAGE_W - MARGIN),
        ];
        let theader = |p: &mut Page, y: f64| {
            p.color(0.1, 0.1, 0.1);
            p.text(MARGIN, y, 9.0, true, "Time");
            for (h, right) in tcols {
                p.text_right(right, y, 9.0, true, h);
            }
            p.line(MARGIN, y - 4.0, PAGE_W - MARGIN, y - 4.0);
        };
        y -= 22.0;
        if y < MARGIN + 80.0 {
            pages.push(std::mem::replace(&mut p, Page::new()));
            y = PAGE_H - MARGIN - 10.0;
        }
        p.color(0.1, 0.1, 0.1);
        p.text(MARGIN, y, 12.0, true, "Over time");
        y -= 20.0;
        theader(&mut p, y);
        y -= row_h + 2.0;
        for (i, (label, tp)) in r.timeline.iter().enumerate() {
            if y < MARGIN + 20.0 {
                pages.push(std::mem::replace(&mut p, Page::new()));
                y = PAGE_H - MARGIN - 10.0;
                theader(&mut p, y);
                y -= row_h + 2.0;
            }
            if i % 2 == 1 {
                p.color(0.965, 0.97, 0.98);
                p.rect(MARGIN, y - 4.0, PAGE_W - 2.0 * MARGIN, row_h);
            }
            let empty = tp.internet_down + tp.internet_up + tp.lan_down + tp.lan_up == 0;
            if empty {
                p.color(0.55, 0.55, 0.55);
            } else {
                p.color(0.12, 0.12, 0.12);
            }
            p.text(MARGIN, y, 9.0, false, label);
            let vals = [tp.internet_down, tp.internet_up, tp.internet_down + tp.internet_up, tp.lan_down + tp.lan_up];
            for ((_, right), v) in tcols.iter().zip(vals) {
                p.text_right(*right, y, 9.0, false, &bytes(v));
            }
            y -= row_h;
        }
    }
    pages.push(p);

    // Assemble the file.
    let n_pages = pages.len();
    let mut objects: Vec<String> = Vec::new();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..n_pages).map(|i| format!("{} 0 R", 5 + i * 2)).collect();
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), n_pages));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into());
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into());
    for (i, page) in pages.iter().enumerate() {
        let content_id = 6 + i * 2;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            PAGE_W, PAGE_H, content_id
        ));
        let footer = format!(
            "0.5 0.5 0.5 rg BT /F1 8 Tf {:.2} 20 Td {} Tj ET\n",
            MARGIN,
            pdf_text(&format!("{} • page {} of {}", crate::APP_NAME, i + 1, n_pages))
        );
        let stream = format!("{}{}", page.ops, footer);
        objects.push(format!("<< /Length {} >>\nstream\n{}endstream", stream.len(), stream));
    }

    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objects.len() + 1, xref).as_bytes(),
    );
    crate::fsutil::atomic_write(path, &out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_xlsx_and_pdf() {
        let rows = (0..70)
            .map(|i| UsageRow {
                name: format!("App number {i} with a fairly long name (x86)"),
                path: format!(r"C:\Program Files\App{i}\app.exe"),
                internet_down: 1_000_000 * (70 - i) as u64,
                internet_up: 50_000 * i as u64,
                lan_down: 1234,
                lan_up: 0,
            })
            .collect();
        let timeline = (0..30)
            .map(|d| TimelinePoint { start: d * 86400, internet_down: (d as u64 + 1) * 9_000_000, internet_up: 700_000, ..Default::default() })
            .collect();
        let r = build("Monthly internet usage", 0, 30 * 86400, rows, timeline, Bucket::Day);
        let dir = std::env::temp_dir().join("netmon-report-test");
        write_xlsx(&r, &dir.join("r.xlsx")).unwrap();
        write_pdf(&r, &dir.join("r.pdf")).unwrap();
        let pdf = std::fs::read(dir.join("r.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        assert!(std::fs::metadata(dir.join("r.xlsx")).unwrap().len() > 4000);
    }
}
