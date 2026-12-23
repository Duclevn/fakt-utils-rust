//! Lists in the window. A list that is made anew loses the keyboard's focus and its scroll position, so what
//! is in sight is changed row by row.

use slint::{Model, ModelRc, SharedString, VecModel};

pub fn set<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    for (i, row) in rows.into_iter().enumerate() {
        match model.row_data(i) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(i, row),
            None => model.push(row),
        }
    }
}

/// Changes the list a property holds; `put` gives it one when it has none yet.
pub fn fill<T: Clone + PartialEq + 'static>(now: ModelRc<T>, rows: Vec<T>, put: impl FnOnce(ModelRc<T>)) {
    match now.as_any().downcast_ref::<VecModel<T>>() {
        Some(model) => set(model, rows),
        None => put(ModelRc::new(VecModel::from(rows))),
    }
}

/// The next entry of a list that starts with what was typed; one letter again and again goes from one to
/// the next. "BE - Belgium" is found by both of its parts.
pub fn starting(entries: &ModelRc<SharedString>, typed: &str, now: usize) -> Option<usize> {
    let typed = typed.to_lowercase();
    let first = typed.chars().next()?;
    let is_one_letter = typed.chars().all(|c| c == first);
    let wanted = if is_one_letter { &typed[..first.len_utf8()] } else { &typed };
    let count = entries.row_count();
    let from = now + usize::from(is_one_letter);
    (0..count).map(|i| (from + i) % count).find(|i| {
        let entry = entries.row_data(*i).unwrap_or_default().to_lowercase();
        entry.starts_with(wanted) || entry.split_once(" - ").is_some_and(|(_, name)| name.starts_with(wanted))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_finds_an_entry() {
        let entries = ModelRc::new(VecModel::from_slice(&["All countries", "BE - Belgium", "BR - Brazil", "DE - Germany"].map(SharedString::from)));
        assert_eq!(starting(&entries, "b", 0), Some(1));
        assert_eq!(starting(&entries, "bb", 1), Some(2));
        assert_eq!(starting(&entries, "b", 2), Some(1));
        assert_eq!(starting(&entries, "br", 1), Some(2));
        assert_eq!(starting(&entries, "Ger", 0), Some(3));
        assert_eq!(starting(&entries, "x", 0), None);
        assert_eq!(starting(&ModelRc::default(), "x", 0), None);
    }
}
