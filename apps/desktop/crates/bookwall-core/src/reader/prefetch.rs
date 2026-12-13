/// Pages worth having decoded while `current` is shown, most urgent first:
/// the current page, then alternately the pages ahead and behind it, up to
/// `ahead` and `behind` pages away.
#[must_use]
pub fn prefetch_order(
    current: usize,
    page_count: usize,
    ahead: usize,
    behind: usize,
) -> Vec<usize> {
    if current >= page_count {
        return Vec::new();
    }
    let mut order = vec![current];
    for distance in 1..=ahead.max(behind) {
        if distance <= ahead && current + distance < page_count {
            order.push(current + distance);
        }
        if distance <= behind && distance <= current {
            order.push(current - distance);
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_page_comes_first_then_nearest_neighbours() {
        assert_eq!(prefetch_order(5, 100, 3, 1), [5, 6, 4, 7, 8]);
    }

    #[test]
    fn stays_inside_the_book() {
        assert_eq!(prefetch_order(0, 3, 4, 2), [0, 1, 2]);
        assert_eq!(prefetch_order(2, 3, 4, 2), [2, 1, 0]);
        assert!(prefetch_order(3, 3, 4, 2).is_empty());
    }
}
