use std::collections::HashMap;

use super::types::{LogEntry, LogKind, compact_text, format_sequence};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct TextPosition {
    pub(super) sequence: u64,
    pub(super) byte: usize,
}

#[derive(Default)]
pub(super) struct LogStore {
    pub(super) rows: Vec<LogEntry>,
    pub(super) display_text: Vec<String>,
    pub(super) search_text: Vec<String>,
    pub(super) sequence_text: Vec<String>,
    pub(super) visible_indices: Vec<usize>,
    pub(super) visible_rank: HashMap<u64, usize>,
    pub(super) sequence_index: HashMap<u64, usize>,
    pub(super) query_folded: String,
    pub(super) kinds: Vec<LogKind>,
    #[cfg(test)]
    pub(super) visible_rebuilds: usize,
}

impl LogStore {
    pub(super) fn set_rows(&mut self, rows: Vec<LogEntry>) -> bool {
        if self.rows == rows {
            return false;
        }
        self.rows = rows;
        self.rebuild_all();
        true
    }

    pub(super) fn append(&mut self, row: LogEntry) -> bool {
        if self.sequence_index.contains_key(&row.sequence) {
            return false;
        }
        let index = self.rows.len();
        let display = compact_text(&row.text);
        let search = display.to_lowercase();
        let visible = self.matches_cached(row.kind, &search);
        self.sequence_index.insert(row.sequence, index);
        self.rows.push(row);
        self.display_text.push(display);
        self.search_text.push(search);
        self.sequence_text
            .push(format_sequence(self.rows[index].sequence));
        if visible {
            let rank = self.visible_indices.len();
            self.visible_indices.push(index);
            self.visible_rank.insert(self.rows[index].sequence, rank);
        }
        true
    }

    pub(super) fn upsert(&mut self, row: LogEntry) -> bool {
        let Some(index) = self.sequence_index.get(&row.sequence).copied() else {
            self.append(row);
            return false;
        };
        if self.rows[index] == row {
            return false;
        }
        let was_visible = self.contains_visible_sequence(row.sequence);
        if self.rows[index].text != row.text {
            self.display_text[index] = compact_text(&row.text);
            self.search_text[index] = self.display_text[index].to_lowercase();
        }
        let is_visible = self.matches_cached(row.kind, &self.search_text[index]);
        self.rows[index] = row;
        if was_visible != is_visible {
            self.rebuild_visible();
        }
        true
    }

    pub(super) fn truncate(&mut self, max_rows: usize) -> bool {
        if self.rows.len() <= max_rows {
            return false;
        }
        let remove = self.rows.len() - max_rows;
        self.rows.drain(..remove);
        self.display_text.drain(..remove);
        self.search_text.drain(..remove);
        self.sequence_text.drain(..remove);
        self.rebuild_indices();
        self.rebuild_visible();
        true
    }

    pub(super) fn clear(&mut self) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        self.rows.clear();
        self.display_text.clear();
        self.search_text.clear();
        self.sequence_text.clear();
        self.visible_indices.clear();
        self.visible_rank.clear();
        self.sequence_index.clear();
        true
    }

    pub(super) fn set_filter(&mut self, query: String, kinds: Vec<LogKind>) -> bool {
        let query_folded = query.to_lowercase();
        if self.query_folded == query_folded && self.kinds == kinds {
            return false;
        }
        self.query_folded = query_folded;
        self.kinds = kinds;
        self.rebuild_visible();
        true
    }

    pub(super) fn row(&self, visible_index: usize) -> Option<&LogEntry> {
        self.visible_indices
            .get(visible_index)
            .and_then(|index| self.rows.get(*index))
    }

    pub(super) fn display(&self, visible_index: usize) -> Option<&str> {
        self.visible_indices
            .get(visible_index)
            .and_then(|index| self.display_text.get(*index))
            .map(String::as_str)
    }

    pub(super) fn sequence_label(&self, visible_index: usize) -> Option<&str> {
        self.visible_indices
            .get(visible_index)
            .and_then(|index| self.sequence_text.get(*index))
            .map(String::as_str)
    }

    pub(super) fn visible_position(&self, sequence: u64) -> Option<usize> {
        self.visible_rank.get(&sequence).copied()
    }

    pub(super) fn contains_visible_sequence(&self, sequence: u64) -> bool {
        self.visible_rank.contains_key(&sequence)
    }

    pub(super) fn matches_cached(&self, kind: LogKind, search_text: &str) -> bool {
        (self.kinds.is_empty() || self.kinds.contains(&kind))
            && (self.query_folded.is_empty() || search_text.contains(&self.query_folded))
    }

    pub(super) fn rebuild_all(&mut self) {
        self.display_text = self
            .rows
            .iter()
            .map(|row| compact_text(&row.text))
            .collect();
        self.search_text = self
            .display_text
            .iter()
            .map(|text| text.to_lowercase())
            .collect();
        self.sequence_text = self
            .rows
            .iter()
            .map(|row| format_sequence(row.sequence))
            .collect();
        self.rebuild_indices();
        self.rebuild_visible();
    }

    pub(super) fn rebuild_indices(&mut self) {
        self.sequence_index.clear();
        self.sequence_index.extend(
            self.rows
                .iter()
                .enumerate()
                .map(|(index, row)| (row.sequence, index)),
        );
    }

    pub(super) fn rebuild_visible(&mut self) {
        #[cfg(test)]
        {
            self.visible_rebuilds += 1;
        }
        self.visible_indices.clear();
        self.visible_rank.clear();
        for (index, row) in self.rows.iter().enumerate() {
            if self.matches_cached(row.kind, &self.search_text[index]) {
                let rank = self.visible_indices.len();
                self.visible_indices.push(index);
                self.visible_rank.insert(row.sequence, rank);
            }
        }
    }
}

