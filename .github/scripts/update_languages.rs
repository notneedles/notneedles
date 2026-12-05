//! Rewrites the `cat languages.txt` block of the profile README.
//!
//! Usage: update_languages <path-to-README>  (TSV `language<TAB>bytes` on stdin)
//!
//! Standard library only. Build with `rustc --edition 2021 -O update_languages.rs`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::process;

/// Languages left out of the stats (styles and markup). Edit freely.
const EXCLUDED: &[&str] = &["CSS", "SCSS", "Sass", "Less", "Stylus", "HTML", "Handlebars"];

/// The README line that introduces the block.
const COMMAND_LINE: &str = "needles@github:~$ cat languages.txt";

const MAX_ROWS: usize = 5;
const MIN_PERCENT: f64 = 0.1;
/// Number of full cells that a 100% bar spans.
const BAR_WIDTH: usize = 30;
/// Minimum width of the name column, including at least one space after the name.
const LABEL_WIDTH: usize = 12;
const LABEL_GAP: usize = 1;
/// Full block (U+2588).
const FULL: char = '\u{2588}';
/// Left half block (U+258C), drawn at the end of a bar with an odd number of half cells.
const HALF: char = '\u{258C}';

/// Bar length in half cells: rounded, at least 1 for any shown row, at most `2 * BAR_WIDTH`.
fn bar_halves(percent: f64) -> usize {
    let max = 2 * BAR_WIDTH;
    let halves = (percent / 100.0 * max as f64).round();
    if halves < 1.0 {
        1
    } else if halves > max as f64 {
        max
    } else {
        halves as usize
    }
}

/// Solid bar: `halves / 2` full blocks, plus a half block if `halves` is odd.
fn render_bar(halves: usize) -> String {
    let mut bar: String = std::iter::repeat(FULL).take(halves / 2).collect();
    if halves % 2 == 1 {
        bar.push(HALF);
    }
    bar
}

/// Sums bytes per language, skipping excluded languages.
fn aggregate(input: &str) -> Result<BTreeMap<String, u64>, String> {
    let mut totals: BTreeMap<String, u64> = BTreeMap::new();
    for (index, raw) in input.lines().enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let malformed = || format!("malformed input line {}: {:?}", index + 1, line);
        let mut fields = line.split('\t');
        let name = fields.next().unwrap_or("").trim();
        let bytes = fields.next().ok_or_else(malformed)?.trim();
        if fields.next().is_some() || name.is_empty() {
            return Err(malformed());
        }
        let bytes: u64 = bytes.parse().map_err(|_| malformed())?;
        if EXCLUDED.contains(&name) {
            continue;
        }
        let entry = totals.entry(name.to_string()).or_insert(0);
        *entry = entry.checked_add(bytes).ok_or_else(malformed)?;
    }
    Ok(totals)
}

/// Picks the languages to show, with their percentages.
fn top_languages(totals: &BTreeMap<String, u64>) -> Result<Vec<(String, f64)>, String> {
    let total: u64 = totals.values().sum();
    if total == 0 {
        return Err("no usable language data on stdin (total is 0)".to_string());
    }
    let mut sorted: Vec<(&String, &u64)> = totals.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    Ok(sorted
        .into_iter()
        .map(|(name, bytes)| (name.clone(), *bytes as f64 / total as f64 * 100.0))
        .filter(|(_, percent)| *percent >= MIN_PERCENT)
        .take(MAX_ROWS)
        .collect())
}

/// Renders one line per language: padded name, percent (width 5, one decimal), `%`,
/// two spaces, then the solid bar. No trailing whitespace.
fn render_rows(languages: &[(String, f64)]) -> Vec<String> {
    let longest = languages
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    let width = if longest > LABEL_WIDTH - LABEL_GAP {
        longest + LABEL_GAP
    } else {
        LABEL_WIDTH
    };
    languages
        .iter()
        .map(|(name, percent)| {
            let bar = render_bar(bar_halves(*percent));
            format!("{:<width$}{:>5.1}%  {}", name, percent, bar, width = width)
        })
        .collect()
}

/// Replaces the lines after the command line, up to the next empty line.
fn replace_section(readme: &str, rows: &[String]) -> Result<String, String> {
    let lines: Vec<&str> = readme.split_inclusive('\n').collect();
    let is_command = |l: &&str| l.trim_end_matches('\n') == COMMAND_LINE;
    let matches: Vec<usize> = (0..lines.len()).filter(|&i| is_command(&lines[i])).collect();
    let start = match matches.len() {
        0 => return Err(format!("line {:?} not found in README", COMMAND_LINE)),
        1 => matches[0],
        n => return Err(format!("line {:?} appears {} times in README", COMMAND_LINE, n)),
    };
    if !lines[start].ends_with('\n') {
        return Err(format!("no empty line after {:?} in README", COMMAND_LINE));
    }
    let end = (start + 1..lines.len())
        .find(|&i| lines[i] == "\n")
        .ok_or_else(|| format!("no empty line after {:?} in README", COMMAND_LINE))?;

    let mut out = String::with_capacity(readme.len() + 256);
    for line in &lines[..=start] {
        out.push_str(line);
    }
    for row in rows {
        out.push_str(row);
        out.push('\n');
    }
    for line in &lines[end..] {
        out.push_str(line);
    }
    Ok(out)
}

/// Full pipeline: TSV + README text -> new README text.
fn update(readme: &str, tsv: &str) -> Result<String, String> {
    let totals = aggregate(tsv)?;
    let languages = top_languages(&totals)?;
    replace_section(readme, &render_rows(&languages))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.len() != 2 {
        return Err("usage: update_languages <path-to-README> < languages.tsv".to_string());
    }
    let path = &args[1];
    let mut tsv = String::new();
    io::stdin()
        .read_to_string(&mut tsv)
        .map_err(|e| format!("cannot read stdin: {}", e))?;
    let readme = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path, e))?;
    let updated = update(&readme, &tsv)?;
    if updated == readme {
        println!("{} unchanged", path);
    } else {
        fs::write(path, updated).map_err(|e| format!("cannot write {}: {}", path, e))?;
        println!("{} updated", path);
    }
    Ok(())
}

fn main() {
    if let Err(message) = run() {
        eprintln!("update_languages: error: {}", message);
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected bar: `full` full blocks, plus a half block if `half`.
    fn bar(full: usize, half: bool) -> String {
        let mut s: String = std::iter::repeat('\u{2588}').take(full).collect();
        if half {
            s.push('\u{258C}');
        }
        s
    }

    const README: &str = "```console\nneedles@github:~$ cat stack.txt\nlanguages    Rust\n\nneedles@github:~$ cat languages.txt\nOld          row\nAnother old row\n\nneedles@github:~$ cat motto.txt\nRewrite it in Rust.\n```\n\n[Link](https://example.com)\n";

    #[test]
    fn aggregates_and_excludes() {
        let tsv = "Rust\t100\nCSS\t5000\nRust\t50\r\nHTML\t9\n\nGo\t7\nSCSS\t1\n";
        let totals = aggregate(tsv).unwrap();
        assert_eq!(totals.len(), 2);
        assert_eq!(totals["Rust"], 150);
        assert_eq!(totals["Go"], 7);
        for name in EXCLUDED {
            assert!(!totals.contains_key(*name));
        }
    }

    #[test]
    fn percent_ignores_excluded_bytes() {
        let totals = aggregate("Rust\t3\nGo\t1\nHTML\t1000000\n").unwrap();
        let top = top_languages(&totals).unwrap();
        assert_eq!(top[0], ("Rust".to_string(), 75.0));
        assert_eq!(top[1], ("Go".to_string(), 25.0));
    }

    #[test]
    fn top_five_ties_by_name_and_threshold() {
        let tsv = "B\t100\nA\t100\nC\t90\nD\t80\nE\t70\nF\t60\n";
        let top = top_languages(&aggregate(tsv).unwrap()).unwrap();
        let names: Vec<&str> = top.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["A", "B", "C", "D", "E"]);

        // 1 byte out of 2001 is about 0.05%, below the threshold.
        let top = top_languages(&aggregate("Rust\t2000\nTiny\t1\n").unwrap()).unwrap();
        assert_eq!(top.len(), 1);
        // 1 byte out of 1000 is exactly 0.1%, kept.
        let top = top_languages(&aggregate("Rust\t999\nTiny\t1\n").unwrap()).unwrap();
        assert_eq!(top.len(), 2);
    }

    #[test]
    fn renders_percent_and_bar() {
        let rows = render_rows(&[
            ("Rust".to_string(), 59.3),
            ("TypeScript".to_string(), 28.9),
            ("JavaScript".to_string(), 8.4),
            ("Python".to_string(), 1.8),
            ("Go".to_string(), 1.1),
            ("All".to_string(), 100.0),
        ]);
        assert_eq!(rows[0], format!("Rust         59.3%  {}", bar(18, false)));
        assert_eq!(rows[1], format!("TypeScript   28.9%  {}", bar(8, true)));
        assert_eq!(rows[2], format!("JavaScript    8.4%  {}", bar(2, true)));
        assert_eq!(rows[3], format!("Python        1.8%  {}", bar(0, true)));
        assert_eq!(rows[4], format!("Go            1.1%  {}", bar(0, true)));
        assert_eq!(rows[5], format!("All         100.0%  {}", bar(30, false)));
        assert_eq!(rows[0], "Rust         59.3%  ██████████████████");
        assert_eq!(rows[1], "TypeScript   28.9%  ████████▌");
        for row in &rows {
            assert_eq!(row.trim_end(), row.as_str());
            assert!(!row.contains('\u{2591}'));
        }
    }

    #[test]
    fn bar_rounding() {
        // 30 cells = 100%, so one half cell = 1/60 of 100%.
        assert_eq!(bar_halves(59.3), 36); // 35.58
        assert_eq!(bar_halves(28.9), 17); // 17.34
        assert_eq!(bar_halves(8.4), 5); // 5.04
        assert_eq!(bar_halves(1.8), 1); // 1.08
        assert_eq!(bar_halves(1.1), 1); // 0.66 rounds up to 1
        assert_eq!(bar_halves(2.5), 2); // 1.5 rounds away from zero
        assert_eq!(bar_halves(2.4), 1); // 1.44
        // Any shown row gets at least one half cell.
        assert_eq!(bar_halves(0.1), 1); // 0.06
        assert_eq!(bar_halves(0.0), 1);
        // 100% is the full 30 cells, and nothing goes past it.
        assert_eq!(bar_halves(100.0), 60);
        assert_eq!(bar_halves(99.5), 60); // 59.7
        assert_eq!(bar_halves(99.0), 59); // 59.4
        assert_eq!(bar_halves(150.0), 60);

        assert_eq!(render_bar(1), "\u{258C}");
        assert_eq!(render_bar(2), "\u{2588}");
        assert_eq!(render_bar(5), bar(2, true));
        assert_eq!(render_bar(60), bar(30, false));
        assert_eq!(render_bar(59), bar(29, true));

        let rows = render_rows(&[("A".to_string(), 0.1), ("B".to_string(), 99.0)]);
        assert_eq!(rows[0], format!("A             0.1%  {}", bar(0, true)));
        assert_eq!(rows[1], format!("B            99.0%  {}", bar(29, true)));
        // Percent rounding to one decimal.
        let rows = render_rows(&[("A".to_string(), 33.333_333), ("B".to_string(), 8.36)]);
        assert!(rows[0].starts_with(&format!("{:<12} 33.3%  ", "A")));
        assert!(rows[1].starts_with(&format!("{:<12}  8.4%  ", "B")));
    }

    #[test]
    fn widens_label_column_for_long_names() {
        let rows = render_rows(&[("Rust".to_string(), 50.0), ("ABCDEFGHIJK".to_string(), 50.0)]);
        // 11 characters still fits in the default column of 12.
        assert_eq!(rows[1], format!("ABCDEFGHIJK  50.0%  {}", bar(15, false)));
        assert_eq!(rows[0], format!("Rust         50.0%  {}", bar(15, false)));

        let rows = render_rows(&[("Rust".to_string(), 50.0), ("ABCDEFGHIJKL".to_string(), 50.0)]);
        // 12 characters widens the column to 13.
        assert_eq!(rows[1], format!("ABCDEFGHIJKL  50.0%  {}", bar(15, false)));
        assert_eq!(rows[0], format!("Rust          50.0%  {}", bar(15, false)));

        let rows = render_rows(&[
            ("Rust".to_string(), 50.0),
            ("Jupyter Notebook".to_string(), 50.0),
        ]);
        assert_eq!(rows[0], format!("{:<17} 50.0%  {}", "Rust", bar(15, false)));
        assert_eq!(rows[1], format!("Jupyter Notebook  50.0%  {}", bar(15, false)));
    }

    #[test]
    fn replaces_only_the_section() {
        let rows = vec!["Row one".to_string(), "Row two".to_string()];
        let out = replace_section(README, &rows).unwrap();
        let expected = README.replace("Old          row\nAnother old row\n", "Row one\nRow two\n");
        assert_eq!(out, expected);
        // Idempotent.
        assert_eq!(replace_section(&out, &rows).unwrap(), out);
    }

    #[test]
    fn replaces_empty_section() {
        let readme = "a\nneedles@github:~$ cat languages.txt\n\nb\n";
        let out = replace_section(readme, &["X".to_string()]).unwrap();
        assert_eq!(out, "a\nneedles@github:~$ cat languages.txt\nX\n\nb\n");
    }

    #[test]
    fn full_update() {
        let out = update(README, "Rust\t3\nGo\t1\nCSS\t50\n").unwrap();
        assert!(out.contains(&format!(
            "needles@github:~$ cat languages.txt\nRust         75.0%  {}\nGo           25.0%  {}\n\nneedles@github:~$ cat motto.txt\n",
            bar(22, true),
            bar(7, true)
        )));
        assert!(out.starts_with("```console\nneedles@github:~$ cat stack.txt\n"));
        assert!(out.ends_with("```\n\n[Link](https://example.com)\n"));
    }

    #[test]
    fn error_missing_command_line() {
        let err = replace_section("a\n\nb\n", &[]).unwrap_err();
        assert!(err.contains("not found"));
    }

    #[test]
    fn error_duplicate_command_line() {
        let readme = format!("{}\nx\n\n{}\ny\n\n", COMMAND_LINE, COMMAND_LINE);
        let err = replace_section(&readme, &[]).unwrap_err();
        assert!(err.contains("2 times"));
    }

    #[test]
    fn error_no_empty_line_after_section() {
        let readme = format!("a\n{}\nrow\n", COMMAND_LINE);
        assert!(replace_section(&readme, &[]).is_err());
        assert!(replace_section(COMMAND_LINE, &[]).is_err());
    }

    #[test]
    fn error_no_usable_data() {
        assert!(update(README, "").unwrap_err().contains("total is 0"));
        assert!(update(README, "\n\n").unwrap_err().contains("total is 0"));
        assert!(update(README, "CSS\t100\nHTML\t5\n").unwrap_err().contains("total is 0"));
        assert!(update(README, "Rust\t0\n").unwrap_err().contains("total is 0"));
    }

    #[test]
    fn error_malformed_lines() {
        for bad in &[
            "Rust 100\n",
            "Rust\t\n",
            "Rust\tabc\n",
            "Rust\t-5\n",
            "\t100\n",
            "Rust\t1\t2\n",
            "Rust\t1.5\n",
        ] {
            let err = update(README, bad).unwrap_err();
            assert!(err.contains("malformed"), "{:?} gave {:?}", bad, err);
        }
        let err = aggregate("Rust\t1\nbroken\n").unwrap_err();
        assert!(err.contains("line 2"));
    }
}
