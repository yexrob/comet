//! Files turned into something the phone can show.

use std::fmt::Write;

use serde_json::Value;

/// How many rows of a table are shown.
pub const ROWS: usize = 2_000;

/// A CSV or TSV file as a page with a table. `cut` is said under it when it
/// has more than [`ROWS`].
pub fn table(text: &str, cut: &str) -> String {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let count = |c| first.matches(c).count();
    let comma = ['\t', ';'].into_iter().filter(|c| count(*c) > count(',')).max_by_key(|c| count(*c)).unwrap_or(',');
    let mut rows = rows(text, comma);
    let mut page = String::from(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width'><style>\
         :root{color-scheme:light dark}body{margin:0;font:14px -apple-system,system-ui}\
         table{border-collapse:collapse}td,th{padding:9px 14px;text-align:left;white-space:nowrap;\
         border-bottom:.5px solid #8884;max-width:320px;overflow:hidden;text-overflow:ellipsis}\
         th{position:sticky;top:0;background:Canvas;font-weight:600}\
         td.n{text-align:right;font-variant-numeric:tabular-nums}p{padding:12px 14px;color:#888}</style><table>",
    );
    for (at, row) in rows.by_ref().take(ROWS).enumerate() {
        page.push_str("<tr>");
        for cell in row {
            let is_number = cell.trim().parse::<f64>().is_ok();
            page.push_str(match (at, is_number) {
                (0, _) => "<th>",
                (_, true) => "<td class=n>",
                _ => "<td>",
            });
            escape(&cell, &mut page);
        }
    }
    page.push_str("</table>");
    if rows.next().is_some() {
        page.push_str("<p>");
        escape(cut, &mut page);
    }
    page
}

/// The rows of a file whose cells may be quoted, with line ends and doubled
/// quotes inside.
fn rows(text: &str, comma: char) -> impl Iterator<Item = Vec<String>> {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        chars.peek()?;
        let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' if quoted || cell.is_empty() => quoted = !quoted,
                '\r' if !quoted && chars.peek() == Some(&'\n') => {}
                '\n' if !quoted => break,
                c if c == comma && !quoted => row.push(std::mem::take(&mut cell)),
                c => cell.push(c),
            }
        }
        row.push(cell);
        Some(row)
    })
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

/// A Jupyter notebook as Markdown. `None` when it is not one.
pub fn notebook(bytes: &[u8]) -> Option<String> {
    let book: Value = serde_json::from_slice(bytes).ok()?;
    let language = book["metadata"]["kernelspec"]["language"].as_str().unwrap_or("python");
    let mut out = String::new();
    for cell in book["cells"].as_array()? {
        let source = joined(&cell["source"]);
        match cell["cell_type"].as_str() {
            Some("markdown") => out.push_str(&source),
            Some("code") => {
                fence(language, &source, &mut out);
                for shown in cell["outputs"].as_array().into_iter().flatten() {
                    let data = &shown["data"];
                    let picture = ["image/png", "image/jpeg"].into_iter().find(|kind| data[*kind].is_string());
                    if let Some(kind) = picture {
                        let image: String = joined(&data[kind]).split_whitespace().collect();
                        let _ = write!(out, "\n\n![](data:{kind};base64,{image})");
                    } else if shown["output_type"] == "error" {
                        let line = format!("{}: {}", joined(&shown["ename"]), joined(&shown["evalue"]));
                        fence("", &line, &mut out);
                    } else {
                        let text = if shown["text"].is_null() { &data["text/plain"] } else { &shown["text"] };
                        fence("", &joined(text), &mut out);
                    }
                }
            }
            _ => fence("", &source, &mut out),
        }
        out.push_str("\n\n");
    }
    Some(out)
}

/// Notebooks keep a text whole or as a list of lines.
fn joined(text: &Value) -> String {
    match text {
        Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
        text => text.as_str().unwrap_or_default().to_owned(),
    }
}

fn fence(language: &str, text: &str, out: &mut String) {
    let text = text.trim_end();
    if text.is_empty() {
        return;
    }
    // Longer than any fence inside.
    let mut marks = String::from("```");
    while text.contains(&marks) {
        marks.push('`');
    }
    let _ = write!(out, "\n\n{marks}{language}\n{text}\n{marks}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_may_hold_anything() {
        let read = |text: &str| rows(text, ',').collect::<Vec<_>>();
        assert_eq!(read("a,b\r\n1,\"x, \"\"y\"\"\nz\"\n"), [vec!["a", "b"], vec!["1", "x, \"y\"\nz"]]);
        assert_eq!(read("a,\n"), [["a", ""]]);
        let page = table("名称;数\n<script>;3\n", "");
        assert!(page.contains("<th>名称<th>数<tr><td>&lt;script&gt;<td class=n>3"), "{page}");
    }

    #[test]
    fn a_notebook_becomes_markdown() {
        let book = br##"{"metadata":{},"cells":[
            {"cell_type":"markdown","source":["# T\n","x"]},
            {"cell_type":"code","source":"print('```')","outputs":[
                {"output_type":"stream","text":["1\n","2\n"]},
                {"output_type":"display_data","data":{"image/png":"QUJD\n"}}]}]}"##;
        assert_eq!(
            notebook(book).unwrap().trim_end(),
            "# T\nx\n\n\n\n````python\nprint('```')\n````\n\n```\n1\n2\n```\n\n![](data:image/png;base64,QUJD)"
        );
        assert!(notebook(b"{}").is_none());
    }
}
