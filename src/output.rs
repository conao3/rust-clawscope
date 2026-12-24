use std::borrow::Cow;

use clap::ValueEnum;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::error::{Result, other};

fn is_unsafe_terminal_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

pub fn sanitize_terminal_text(value: &str) -> Cow<'_, str> {
    if !value.chars().any(is_unsafe_terminal_char) {
        return Cow::Borrowed(value);
    }
    let mut sanitized = String::with_capacity(value.len());
    for ch in value.chars() {
        if is_unsafe_terminal_char(ch) {
            sanitized.extend(ch.escape_default());
        } else {
            sanitized.push(ch);
        }
    }
    Cow::Owned(sanitized)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Json,
    Text,
    Table,
}

/// Renders `value` as pretty JSON with a trailing newline.
pub fn render_json(value: &Value) -> Result<String> {
    let mut out = serde_json::to_string_pretty(value).map_err(|error| other(error.to_string()))?;
    out.push('\n');
    Ok(out)
}

/// Renders `value` as titled boxes. A list of objects that share the same flat fields becomes one
/// table with a column per field.
pub fn render_table(title: &str, value: &Value) -> String {
    let mut out = String::new();
    table(title, value, &mut out);
    out
}

fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(string) => string.clone(),
        other => other.to_string(),
    }
}

fn is_scalar(value: &Value) -> bool {
    !matches!(value, Value::Array(_) | Value::Object(_))
}

fn is_cell(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(is_scalar),
        value => is_scalar(value),
    }
}

fn cell_lines(value: &Value) -> Vec<String> {
    let rendered = match value {
        Value::Array(items) if items.is_empty() => "(none)".to_string(),
        Value::Array(items) => items.iter().map(scalar).collect::<Vec<_>>().join("\n"),
        value => scalar(value),
    };
    let rendered = rendered.replace('\t', "    ");
    let lines: Vec<String> = rendered
        .lines()
        .map(|line| sanitize_terminal_text(line).into_owned())
        .collect();
    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
}

fn pad(value: &str, width: usize) -> String {
    format!("{value}{}", " ".repeat(width.saturating_sub(value.width())))
}

/// The lines of every cell of a table row.
type Row = Vec<Vec<String>>;

/// Splits a list of objects into a header and rows of cells, if every object has the same keys in
/// the same order and holds only cell values.
fn uniform_rows(items: &[Value]) -> Option<(Vec<String>, Vec<Row>)> {
    let first = items.first()?.as_object()?;
    if first.is_empty() {
        return None;
    }
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let map = item.as_object()?;
        if !map.keys().eq(first.keys()) || !map.values().all(is_cell) {
            return None;
        }
        rows.push(map.values().map(cell_lines).collect());
    }
    let header = first
        .keys()
        .map(|key| sanitize_terminal_text(key).into_owned())
        .collect();
    Some((header, rows))
}

fn title_bar(title: &str, inner: usize, out: &mut String) {
    let left = (inner - title.width()) / 2;
    out.push_str(&format!("{}\n", "-".repeat(inner + 2)));
    out.push_str(&format!(
        "|{}{title}{}|\n",
        " ".repeat(left),
        " ".repeat(inner - title.width() - left)
    ));
}

fn column_table(title: &str, header: &[String], rows: &[Row], out: &mut String) {
    let mut widths: Vec<usize> = header.iter().map(|name| name.width()).collect();
    for row in rows {
        for (width, lines) in widths.iter_mut().zip(row) {
            *width = lines
                .iter()
                .map(|line| line.width())
                .fold(*width, usize::max);
        }
    }
    let natural = widths.iter().map(|width| width + 3).sum::<usize>() - 1;
    let inner = natural.max(title.width() + 2);
    if let Some(last) = widths.last_mut() {
        *last += inner - natural;
    }

    let border = format!(
        "+{}+\n",
        widths
            .iter()
            .map(|width| "-".repeat(width + 2))
            .collect::<Vec<_>>()
            .join("+")
    );
    let line = |cells: Vec<&str>| {
        let cells: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(cell, width)| pad(cell, *width))
            .collect();
        format!("| {} |\n", cells.join(" | "))
    };

    title_bar(title, inner, out);
    out.push_str(&border);
    out.push_str(&line(header.iter().map(String::as_str).collect()));
    out.push_str(&border);
    for row in rows {
        let height = row.iter().map(Vec::len).max().unwrap_or(0);
        for index in 0..height {
            out.push_str(&line(
                row.iter()
                    .map(|lines| lines.get(index).map_or("", String::as_str))
                    .collect(),
            ));
        }
    }
    out.push_str(&border);
}

fn table(title: &str, value: &Value, out: &mut String) {
    let title = sanitize_terminal_text(title);
    let title = title.as_ref();
    match value {
        Value::Object(map) => {
            let rows: Vec<(String, Vec<String>)> = map
                .iter()
                .filter(|(_, value)| is_cell(value))
                .map(|(key, value)| (sanitize_terminal_text(key).into_owned(), cell_lines(value)))
                .collect();
            let key_width = rows.iter().map(|(key, _)| key.width()).max().unwrap_or(0);
            let value_width = rows
                .iter()
                .flat_map(|(_, lines)| lines.iter().map(|line| line.width()))
                .max()
                .unwrap_or(0);
            let inner = (key_width + value_width + 5).max(title.width() + 2);
            let value_width = inner - key_width - 5;
            title_bar(title, inner, out);
            let border = format!(
                "+{}+{}+\n",
                "-".repeat(key_width + 2),
                "-".repeat(value_width + 2)
            );
            if !rows.is_empty() {
                out.push_str(&border);
                for (key, lines) in &rows {
                    for (index, line) in lines.iter().enumerate() {
                        let key = if index == 0 { key.as_str() } else { "" };
                        out.push_str(&format!(
                            "| {} | {} |\n",
                            pad(key, key_width),
                            pad(line, value_width)
                        ));
                    }
                }
                out.push_str(&border);
            }
            for (key, value) in map.iter().filter(|(_, value)| !is_cell(value)) {
                table(key, value, out);
            }
        }
        Value::Array(items) if !is_cell(value) => {
            if let Some((header, rows)) = uniform_rows(items) {
                column_table(title, &header, &rows, out);
            } else {
                for item in items {
                    table(title, item, out);
                }
            }
        }
        value => {
            let lines = cell_lines(value);
            let width = lines
                .iter()
                .map(|line| line.width())
                .max()
                .unwrap_or(0)
                .max(title.width());
            out.push_str(&format!("{}\n", "-".repeat(width + 4)));
            out.push_str(&format!("| {} |\n", pad(title, width)));
            out.push_str(&format!("+{}+\n", "-".repeat(width + 2)));
            for line in lines {
                out.push_str(&format!("| {} |\n", pad(&line, width)));
            }
            out.push_str(&format!("+{}+\n", "-".repeat(width + 2)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn table_puts_uniform_objects_in_one_table_with_a_column_per_field() {
        let out = render_table(
            "ListItems",
            &json!({"Items": [
                {"Name": "日本", "Tags": ["x", "y"]},
                {"Name": "b", "Tags": []},
            ]}),
        );
        assert_eq!(
            out,
            "\
-------------
| ListItems |
-----------------
|     Items     |
+------+--------+
| Name | Tags   |
+------+--------+
| 日本 | x      |
|      | y      |
| b    | (none) |
+------+--------+
"
        );
    }

    #[test]
    fn table_widens_the_last_column_to_fit_the_title() {
        let out = render_table("A long title", &json!([{"A": 1, "B": 2}]));
        let widths: Vec<usize> = out.lines().map(UnicodeWidthStr::width).collect();
        assert!(widths.windows(2).all(|pair| pair[0] == pair[1]), "{out}");
    }

    #[test]
    fn table_keeps_one_box_per_object_when_fields_differ() {
        for items in [
            json!([{"A": 1}, {"B": 2}]),
            json!([{"A": 1}, {"A": {"C": 2}}]),
            json!([{"A": 1, "B": 2}, {"B": 2, "A": 1}]),
        ] {
            let out = render_table("Items", &items);
            assert_eq!(out.matches("Items").count(), 2, "{out}");
        }
    }

    #[test]
    fn table_aligns_wide_characters() {
        let out = render_table("Review", &json!({"Body": "本文\nab"}));
        let widths: Vec<usize> = out.lines().map(UnicodeWidthStr::width).collect();
        assert!(widths.windows(2).all(|pair| pair[0] == pair[1]), "{out}");
    }
}
