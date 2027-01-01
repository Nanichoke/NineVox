//! Ring buffer SPSC (một luồng ghi, một luồng đọc) không khóa, không cấp phát sau khi tạo.
//!
//! Mẫu `f32` được lưu dạng bit trong `AtomicU32`, nên không cần `unsafe`. Trên x86-64
//! atomic relaxed biên dịch thành lệnh đọc/ghi thường nên không tốn thêm chi phí đáng kể.
//!
//! Tính SPSC được bảo đảm bằng kiểu: `Producer`/`Consumer` không `Clone` và mọi thao tác
//! ghi/đọc đều cần `&mut self`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

struct Shared {
    slots: Box<[AtomicU32]>,
    mask: usize,
    /// Tổng số mẫu đã ghi (tăng vô hạn, tràn số là hợp lệ).
    write: AtomicUsize,
    /// Tổng số mẫu đã đọc.
    read: AtomicUsize,
}

pub struct Producer {
    shared: Arc<Shared>,
}

pub struct Consumer {
    shared: Arc<Shared>,
}

/// Tạo ring buffer. Dung lượng được làm tròn lên lũy thừa của 2.
pub fn ring_buffer(min_capacity: usize) -> (Producer, Consumer) {
    let capacity = min_capacity.max(2).next_power_of_two();
    let shared = Arc::new(Shared {
        slots: (0..capacity).map(|_| AtomicU32::new(0)).collect(),
        mask: capacity - 1,
        write: AtomicUsize::new(0),
        read: AtomicUsize::new(0),
    });
    (
        Producer {
            shared: shared.clone(),
        },
        Consumer { shared },
    )
}

impl Producer {
    /// Ghi nhiều nhất có thể, trả về số mẫu đã ghi. Phần không vừa bị bỏ (overrun).
    pub fn push_slice(&mut self, data: &[f32]) -> usize {
        let s = &*self.shared;
        let write = s.write.load(Ordering::Relaxed);
        let read = s.read.load(Ordering::Acquire);
        let free = s.slots.len() - write.wrapping_sub(read);
        let n = data.len().min(free);
        for (i, sample) in data[..n].iter().enumerate() {
            s.slots[write.wrapping_add(i) & s.mask].store(sample.to_bits(), Ordering::Relaxed);
        }
        s.write.store(write.wrapping_add(n), Ordering::Release);
        n
    }

    pub fn capacity(&self) -> usize {
        self.shared.slots.len()
    }
}

impl Consumer {
    /// Đọc nhiều nhất có thể, trả về số mẫu đã đọc.
    pub fn pop_slice(&mut self, out: &mut [f32]) -> usize {
        let s = &*self.shared;
        let read = s.read.load(Ordering::Relaxed);
        let write = s.write.load(Ordering::Acquire);
        let n = out.len().min(write.wrapping_sub(read));
        for (i, sample) in out[..n].iter_mut().enumerate() {
            *sample =
                f32::from_bits(s.slots[read.wrapping_add(i) & s.mask].load(Ordering::Relaxed));
        }
        s.read.store(read.wrapping_add(n), Ordering::Release);
        n
    }

    /// Bỏ tối đa `n` mẫu cũ nhất, trả về số mẫu đã bỏ.
    pub fn discard(&mut self, n: usize) -> usize {
        let s = &*self.shared;
        let read = s.read.load(Ordering::Relaxed);
        let n = n.min(self.len());
        s.read.store(read.wrapping_add(n), Ordering::Release);
        n
    }

    /// Số mẫu đang chờ đọc.
    pub fn len(&self) -> usize {
        let read = self.shared.read.load(Ordering::Relaxed);
        self.shared.write.load(Ordering::Acquire).wrapping_sub(read)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_then_read_keeps_order() {
        let (mut tx, mut rx) = ring_buffer(8);
        assert_eq!(tx.push_slice(&[1.0, 2.0, 3.0]), 3);
        assert_eq!(rx.len(), 3);
        let mut out = [0.0; 3];
        assert_eq!(rx.pop_slice(&mut out), 3);
        assert_eq!(out, [1.0, 2.0, 3.0]);
        assert!(rx.is_empty());
    }

    #[test]
    fn capacity_rounds_up_to_power_of_two() {
        let (tx, _rx) = ring_buffer(1000);
        assert_eq!(tx.capacity(), 1024);
    }

    #[test]
    fn full_buffer_rejects_excess_and_keeps_old_data() {
        let (mut tx, mut rx) = ring_buffer(4);
        assert_eq!(tx.push_slice(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), 4);
        assert_eq!(tx.push_slice(&[7.0]), 0);
        let mut out = [0.0; 8];
        assert_eq!(rx.pop_slice(&mut out), 4);
        assert_eq!(&out[..4], &[1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn empty_buffer_returns_zero_and_leaves_output_untouched() {
        let (_tx, mut rx) = ring_buffer(4);
        let mut out = [9.0; 2];
        assert_eq!(rx.pop_slice(&mut out), 0);
        assert_eq!(out, [9.0; 2]);
    }

    #[test]
    fn wraparound_keeps_order() {
        let (mut tx, mut rx) = ring_buffer(8);
        let mut next_in = 0.0f32;
        let mut next_out = 0.0f32;
        for _ in 0..100 {
            let chunk: Vec<f32> = (0..5).map(|i| next_in + i as f32).collect();
            assert_eq!(tx.push_slice(&chunk), 5);
            next_in += 5.0;
            let mut out = [0.0; 5];
            assert_eq!(rx.pop_slice(&mut out), 5);
            for v in out {
                assert_eq!(v, next_out);
                next_out += 1.0;
            }
        }
    }

    #[test]
    fn index_overflow_is_harmless() {
        let (mut tx, mut rx) = ring_buffer(4);
        let near_max = usize::MAX - 1;
        tx.shared.write.store(near_max, Ordering::Relaxed);
        tx.shared.read.store(near_max, Ordering::Relaxed);
        assert_eq!(tx.push_slice(&[1.0, 2.0, 3.0, 4.0]), 4);
        let mut out = [0.0; 4];
        assert_eq!(rx.pop_slice(&mut out), 4);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn discard_skips_oldest() {
        let (mut tx, mut rx) = ring_buffer(8);
        tx.push_slice(&[1.0, 2.0, 3.0]);
        assert_eq!(rx.discard(2), 2);
        let mut out = [0.0; 1];
        rx.pop_slice(&mut out);
        assert_eq!(out, [3.0]);
        assert_eq!(rx.discard(5), 0);
    }

    #[test]
    fn two_threads_transfer_everything_in_order() {
        const TOTAL: usize = 200_000;
        let (mut tx, mut rx) = ring_buffer(256);
        let writer = std::thread::spawn(move || {
            let mut sent = 0;
            while sent < TOTAL {
                let end = (sent + 37).min(TOTAL);
                let chunk: Vec<f32> = (sent..end).map(|v| v as f32).collect();
                sent += tx.push_slice(&chunk);
                std::thread::yield_now();
            }
        });
        let mut got = 0;
        let mut out = [0.0; 64];
        while got < TOTAL {
            let n = rx.pop_slice(&mut out);
            for v in &out[..n] {
                assert_eq!(*v, got as f32);
                got += 1;
            }
            if n == 0 {
                std::thread::yield_now();
            }
        }
        writer.join().unwrap();
    }
}
