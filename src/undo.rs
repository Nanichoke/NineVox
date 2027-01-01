//! Hoàn tác cho thay đổi cài đặt.

/// Lịch sử các trạng thái đã chốt. Trong lúc đang kéo chuột thì chưa chốt, nên cả một lần kéo
/// thanh trượt chỉ là một bước hoàn tác.
pub struct Undo<T> {
    committed: T,
    past: Vec<T>,
}

impl<T: Clone + PartialEq> Undo<T> {
    const LIMIT: usize = 100;

    pub fn new(current: T) -> Self {
        Self {
            committed: current,
            past: Vec::new(),
        }
    }

    /// Gọi mỗi khi trạng thái có thể đã đổi. `busy` khi người dùng còn đang giữ chuột.
    pub fn track(&mut self, current: T, busy: bool) {
        if busy || current == self.committed {
            return;
        }
        if self.past.len() == Self::LIMIT {
            self.past.remove(0);
        }
        self.past
            .push(std::mem::replace(&mut self.committed, current));
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// Sửa cả hiện tại lẫn quá khứ mà không thêm bước nào, cho những thứ đổi ngoài ý người dùng như thư mục đã dời chỗ:
    /// hoàn tác không được đưa giá trị đã hết đúng trở lại.
    pub fn rewrite(&mut self, change: impl Fn(&mut T)) {
        change(&mut self.committed);
        self.past.iter_mut().for_each(change);
    }

    /// Trả về trạng thái trước đó và chốt nó làm trạng thái hiện tại.
    pub fn undo(&mut self) -> Option<T> {
        self.committed = self.past.pop()?;
        Some(self.committed.clone())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_drag_is_one_step() {
        let mut u = Undo::new(0);
        assert_eq!(u.undo(), None);
        for v in 1..=5 {
            u.track(v, true);
        }
        u.track(5, false);
        u.track(5, false);
        u.track(9, false);
        assert_eq!(u.undo(), Some(5));
        // Khung hình kế tiếp thấy đúng giá trị vừa hoàn tác: không sinh bước mới.
        u.track(5, false);
        assert_eq!(u.undo(), Some(0));
        assert!(!u.can_undo());
    }

    #[test]
    fn rewriting_adds_no_step_and_reaches_the_past() {
        let mut u = Undo::new(1);
        u.track(2, false);
        u.rewrite(|v| *v += 10);
        u.track(12, false);
        assert_eq!(u.undo(), Some(11));
        assert!(!u.can_undo());
    }

    #[test]
    fn history_is_bounded() {
        let mut u = Undo::new(0);
        for v in 1..=500 {
            u.track(v, false);
        }
        let mut last = 500;
        while let Some(v) = u.undo() {
            last = v;
        }
        assert_eq!(last, 400);
    }
}
