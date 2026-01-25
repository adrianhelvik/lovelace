//! Pre-allocated buffer pool for audio processing.
//!
//! Avoids allocations in the audio thread by pre-allocating buffers.

/// Pool of pre-allocated audio buffers.
pub struct BufferPool {
    free: Vec<Box<[f32]>>,
    block_size: usize,
}

impl BufferPool {
    /// Create a new buffer pool.
    pub fn new(block_size: usize, initial_count: usize) -> Self {
        let mut free = Vec::with_capacity(initial_count);
        for _ in 0..initial_count {
            free.push(vec![0.0; block_size].into_boxed_slice());
        }
        Self { free, block_size }
    }

    /// Acquire a buffer from the pool.
    pub fn acquire(&mut self) -> Box<[f32]> {
        if let Some(mut buf) = self.free.pop() {
            // Clear the buffer
            buf.fill(0.0);
            buf
        } else {
            // Allocate new buffer if pool is empty
            vec![0.0; self.block_size].into_boxed_slice()
        }
    }

    /// Return a buffer to the pool.
    pub fn release(&mut self, buffer: Box<[f32]>) {
        if buffer.len() == self.block_size {
            self.free.push(buffer);
        }
        // Drop buffers of wrong size
    }

    /// Get the block size.
    pub fn block_size(&self) -> usize {
        self.block_size
    }

    /// Get number of available buffers.
    pub fn available(&self) -> usize {
        self.free.len()
    }
}

/// A temporary buffer handle that returns to pool on drop.
pub struct TempBuffer<'a> {
    buffer: Option<Box<[f32]>>,
    pool: &'a mut BufferPool,
}

impl<'a> TempBuffer<'a> {
    pub fn new(pool: &'a mut BufferPool) -> Self {
        Self {
            buffer: Some(pool.acquire()),
            pool,
        }
    }
}

impl<'a> std::ops::Deref for TempBuffer<'a> {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        self.buffer.as_ref().unwrap()
    }
}

impl<'a> std::ops::DerefMut for TempBuffer<'a> {
    fn deref_mut(&mut self) -> &mut [f32] {
        self.buffer.as_mut().unwrap()
    }
}

impl<'a> Drop for TempBuffer<'a> {
    fn drop(&mut self) {
        if let Some(buf) = self.buffer.take() {
            self.pool.release(buf);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_buffer_pool_new() {
        let pool = BufferPool::new(256, 4);
        assert_eq!(pool.block_size(), 256);
        assert_eq!(pool.available(), 4);
    }

    #[test]
    fn test_buffer_acquire_release() {
        let mut pool = BufferPool::new(256, 2);
        assert_eq!(pool.available(), 2);

        let buf = pool.acquire();
        assert_eq!(pool.available(), 1);
        assert_eq!(buf.len(), 256);

        pool.release(buf);
        assert_eq!(pool.available(), 2);
    }

    #[test]
    fn test_buffer_cleared() {
        let mut pool = BufferPool::new(4, 1);
        let mut buf = pool.acquire();
        buf[0] = 1.0;
        buf[1] = 2.0;
        pool.release(buf);

        let buf = pool.acquire();
        assert_eq!(buf[0], 0.0);
        assert_eq!(buf[1], 0.0);
    }
}
