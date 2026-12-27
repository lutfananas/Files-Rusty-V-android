//! Ranking used by the launcher and by file search.

/// Scores `candidate` against `query`; higher is better, `None` means no match.
/// Every whitespace-separated term of the query must match somewhere.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    score_lower(&query.to_lowercase(), &candidate.to_lowercase())
}

/// Same as [`score`] for callers that already hold lower-case strings.
pub fn score_lower(query: &str, candidate: &str) -> Option<i32> {
    let mut total = 0;
    let mut any = false;
    for term in query.split_whitespace() {
        total += score_term(term, candidate)?;
        any = true;
    }
    // Among equal matches the shorter name is the closer one.
    any.then(|| total - (candidate.chars().count() as i32).min(100) / 4)
}

fn score_term(term: &str, cand: &str) -> Option<i32> {
    if cand == term {
        return Some(1000);
    }
    cand.match_indices(term)
        .map(|(i, _)| match i {
            0 => 800,
            _ if is_boundary(cand, i) => 600,
            _ => 400,
        })
        .max()
        .or_else(|| subsequence(term, cand))
}

fn is_boundary(s: &str, i: usize) -> bool {
    s[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric())
}

/// Letters in order with gaps ("wa" -> "whatsapp"). The first letter must start a word,
/// otherwise long file names match almost anything.
fn subsequence(term: &str, cand: &str) -> Option<i32> {
    if term.chars().count() < 2 {
        return None;
    }
    let first = term.chars().next()?;
    cand.char_indices()
        .filter(|&(i, c)| c == first && is_boundary(cand, i))
        .filter_map(|(i, _)| {
            let word = &cand[i..];
            let mut rest = word.char_indices();
            let mut gaps = 0;
            let mut next = 0;
            for t in term.chars() {
                let (pos, c) = rest.find(|&(_, c)| c == t)?;
                if pos > next && !is_boundary(word, pos) {
                    gaps += 1;
                }
                next = pos + c.len_utf8();
            }
            Some(200 - gaps * 25)
        })
        .filter(|&s| s > 100)
        .max()
}

/// Indices of matching candidates, best first; ties keep their input order.
pub fn rank<S: AsRef<str>>(query: &str, candidates: &[S]) -> Vec<usize> {
    let q = query.to_lowercase();
    let mut hits: Vec<(i32, usize)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| score_lower(&q, &c.as_ref().to_lowercase()).map(|s| (s, i)))
        .collect();
    hits.sort_by_key(|&(s, i)| (std::cmp::Reverse(s), i));
    hits.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_prefix_word_then_substring() {
        let c = ["Google Maps", "Maps", "Bitmaps", "Calculator", "Maps Go"];
        assert_eq!(rank("maps", &c), [1, 4, 0, 2]);
    }

    #[test]
    fn initials_and_multi_term() {
        assert!(score("wa", "WhatsApp").is_some());
        assert!(score("yt mus", "YouTube Music").is_some());
        assert!(score("music xyz", "YouTube Music").is_none());
        assert!(score("oogl", "Google").is_some());
        assert!(score("zz", "Google").is_none());
    }

    #[test]
    fn blank_and_unicode_do_not_match_or_panic() {
        assert!(score("", "x").is_none());
        assert!(score("   ", "x").is_none());
        assert!(score("文件", "我的文件").is_some());
        assert!(score("éa", "Éclair à la").is_some());
        assert!(score("x", "").is_none());
    }
}
