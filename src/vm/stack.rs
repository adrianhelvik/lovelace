//! Operand stack for the Lovelace VM.

use super::value::Value;

/// Fixed-size operand stack.
pub struct Stack {
    values: Vec<Value>,
    top: usize,
}

impl Stack {
    /// Maximum stack size.
    pub const MAX_SIZE: usize = 65536;

    pub fn new() -> Self {
        Self {
            values: Vec::with_capacity(256),
            top: 0,
        }
    }

    /// Push a value onto the stack.
    #[inline]
    pub fn push(&mut self, value: Value) {
        if self.top >= self.values.len() {
            self.values.push(value);
        } else {
            self.values[self.top] = value;
        }
        self.top += 1;
    }

    /// Pop a value from the stack.
    #[inline]
    pub fn pop(&mut self) -> Value {
        debug_assert!(self.top > 0, "stack underflow");
        self.top -= 1;
        std::mem::replace(&mut self.values[self.top], Value::None)
    }

    /// Peek at the top value without removing it.
    #[inline]
    pub fn peek(&self) -> &Value {
        debug_assert!(self.top > 0, "stack underflow");
        &self.values[self.top - 1]
    }

    /// Peek at a value at a specific depth (0 = top).
    #[inline]
    pub fn peek_at(&self, depth: usize) -> &Value {
        debug_assert!(self.top > depth, "stack underflow");
        &self.values[self.top - 1 - depth]
    }

    /// Get a mutable reference to a value at a specific depth.
    #[inline]
    pub fn peek_at_mut(&mut self, depth: usize) -> &mut Value {
        debug_assert!(self.top > depth, "stack underflow");
        let idx = self.top - 1 - depth;
        &mut self.values[idx]
    }

    /// Get a value at an absolute index (from bottom).
    #[inline]
    pub fn get(&self, index: usize) -> &Value {
        debug_assert!(index < self.top, "stack index out of bounds");
        &self.values[index]
    }

    /// Set a value at an absolute index.
    #[inline]
    pub fn set(&mut self, index: usize, value: Value) {
        debug_assert!(index < self.top, "stack index out of bounds");
        self.values[index] = value;
    }

    /// Current stack size.
    #[inline]
    pub fn len(&self) -> usize {
        self.top
    }

    /// Check if stack is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.top == 0
    }

    /// Reset the stack to a given size (for function returns).
    #[inline]
    pub fn truncate(&mut self, size: usize) {
        debug_assert!(size <= self.top, "cannot truncate to larger size");
        self.top = size;
    }

    /// Get the current top index.
    #[inline]
    pub fn top(&self) -> usize {
        self.top
    }

    /// Pop n values and return them as a vec.
    pub fn pop_n(&mut self, n: usize) -> Vec<Value> {
        let mut result = Vec::with_capacity(n);
        for _ in 0..n {
            result.push(self.pop());
        }
        result.reverse();
        result
    }

    /// Duplicate the top value.
    #[inline]
    pub fn dup(&mut self) {
        let value = self.peek().clone();
        self.push(value);
    }

    /// Swap the top two values.
    #[inline]
    pub fn swap(&mut self) {
        debug_assert!(self.top >= 2, "stack underflow");
        self.values.swap(self.top - 1, self.top - 2);
    }
}

impl Default for Stack {
    fn default() -> Self {
        Self::new()
    }
}

/// Call frame for tracking function invocations.
#[derive(Debug, Clone)]
pub struct CallFrame {
    /// Index into the closure array.
    pub closure_idx: usize,
    /// Instruction pointer within the chunk.
    pub ip: usize,
    /// Base pointer (start of this frame's slots on the stack).
    pub bp: usize,
}

impl CallFrame {
    pub fn new(closure_idx: usize, bp: usize) -> Self {
        Self {
            closure_idx,
            ip: 0,
            bp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_push_pop() {
        let mut stack = Stack::new();
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));
        stack.push(Value::Int(3));

        assert_eq!(stack.len(), 3);
        assert!(matches!(stack.pop(), Value::Int(3)));
        assert!(matches!(stack.pop(), Value::Int(2)));
        assert!(matches!(stack.pop(), Value::Int(1)));
        assert!(stack.is_empty());
    }

    #[test]
    fn test_peek() {
        let mut stack = Stack::new();
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));

        assert!(matches!(stack.peek(), Value::Int(2)));
        assert!(matches!(stack.peek_at(0), Value::Int(2)));
        assert!(matches!(stack.peek_at(1), Value::Int(1)));
    }

    #[test]
    fn test_get_set() {
        let mut stack = Stack::new();
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));

        assert!(matches!(stack.get(0), Value::Int(1)));
        stack.set(0, Value::Int(100));
        assert!(matches!(stack.get(0), Value::Int(100)));
    }

    #[test]
    fn test_truncate() {
        let mut stack = Stack::new();
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));
        stack.push(Value::Int(3));

        stack.truncate(1);
        assert_eq!(stack.len(), 1);
        assert!(matches!(stack.peek(), Value::Int(1)));
    }

    #[test]
    fn test_pop_n() {
        let mut stack = Stack::new();
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));
        stack.push(Value::Int(3));

        let values = stack.pop_n(2);
        assert_eq!(values.len(), 2);
        assert!(matches!(values[0], Value::Int(2)));
        assert!(matches!(values[1], Value::Int(3)));
    }

    #[test]
    fn test_dup() {
        let mut stack = Stack::new();
        stack.push(Value::Int(42));
        stack.dup();

        assert_eq!(stack.len(), 2);
        assert!(matches!(stack.pop(), Value::Int(42)));
        assert!(matches!(stack.pop(), Value::Int(42)));
    }

    #[test]
    fn test_swap() {
        let mut stack = Stack::new();
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));
        stack.swap();

        assert!(matches!(stack.pop(), Value::Int(1)));
        assert!(matches!(stack.pop(), Value::Int(2)));
    }
}
