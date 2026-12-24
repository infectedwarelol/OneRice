const EXACT: i32 = 1000;
const PREFIX: i32 = 800;
const WORD_PREFIX: i32 = 650;
const INITIALS: i32 = 560;
const SUBSTRING: i32 = 450;
const SCATTERED: i32 = 250;
const LONGEST_PENALTY: i32 = 60;

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

fn scattered(query: &str, candidate: &str) -> Option<i32> {
    let mut positions = Vec::with_capacity(query.len());
    let mut characters = candidate.chars().enumerate();
    for wanted in query.chars() {
        positions.push(characters.find(|(_, character)| *character == wanted)?.0);
    }
    let span = positions.last()? - positions.first()? + 1;
    let gaps = span - positions.len();
    (gaps <= positions.len() * 2).then(|| SCATTERED - (gaps as i32 * 15).min(200))
}

fn score_term(term: &str, candidate: &str) -> Option<i32> {
    let score = if candidate == term {
        EXACT
    } else if candidate.starts_with(term) {
        PREFIX
    } else if words(candidate).any(|word| word.starts_with(term)) {
        WORD_PREFIX
    } else if words(candidate)
        .filter_map(|word| word.chars().next())
        .collect::<String>()
        .starts_with(term)
    {
        INITIALS
    } else if candidate.contains(term) {
        SUBSTRING
    } else {
        scattered(term, candidate)?
    };
    let length = i32::try_from(candidate.chars().count()).unwrap_or(LONGEST_PENALTY);
    Some(score - length.min(LONGEST_PENALTY))
}

pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let candidate = candidate.to_lowercase();
    if let Some(whole) = score_term(&query, &candidate) {
        return Some(whole);
    }
    let mut lowest = i32::MAX;
    for term in query.split_whitespace() {
        lowest = lowest.min(score_term(term, &candidate)?);
    }
    Some(lowest - 50)
}

pub fn rank<'a, T>(
    query: &str,
    candidates: impl IntoIterator<Item = (T, &'a str, i32)>,
    limit: usize,
) -> Vec<T> {
    let mut scored: Vec<(i32, &str, T)> = candidates
        .into_iter()
        .filter_map(|(item, name, bonus)| {
            score(query, name).map(|score| (score + bonus, name, item))
        })
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(right.1)));
    scored.truncate(limit);
    scored.into_iter().map(|(_, _, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked<'a>(query: &str, names: &[&'a str]) -> Vec<&'a str> {
        rank(query, names.iter().map(|name| (*name, *name, 0)), 10)
    }

    #[test]
    fn orders_by_match_quality() {
        assert_eq!(
            ranked(
                "fire",
                &["Campfire", "Bonsai Fire", "Firefox", "Fire", "File Reader"]
            ),
            ["Fire", "Firefox", "Bonsai Fire", "Campfire", "File Reader"]
        );
    }

    #[test]
    fn matches_initials_typos_by_omission_and_word_order() {
        assert_eq!(
            ranked("vsc", &["Discovery", "Visual Studio Code"])[0],
            "Visual Studio Code"
        );
        assert_eq!(ranked("frfx", &["Firefox", "Files"]), ["Firefox"]);
        assert_eq!(ranked("code studio", &["Visual Studio Code"]).len(), 1);
    }

    #[test]
    fn rejects_unrelated_and_empty_queries() {
        assert!(ranked("zzz", &["Firefox"]).is_empty());
        assert!(ranked("  ", &["Firefox"]).is_empty());
        assert!(ranked("ae", &["a very long name that ends with e"]).len() <= 1);
        assert!(score("ÉTÉ", "Un été").is_some());
    }

    #[test]
    fn bonus_breaks_close_ties_and_limit_applies() {
        let order = rank("st", [("a", "Steam", 0), ("b", "Store", 20)], 1);
        assert_eq!(order, ["b"]);
    }
}
