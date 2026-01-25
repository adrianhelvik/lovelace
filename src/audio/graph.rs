//! Signal graph for audio processing.
//!
//! Manages nodes and their connections, handles topological sorting
//! and hot-swapping for live coding.

use std::collections::HashMap;

use super::BufferPool;

/// Unique identifier for signal graph nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

static NODE_ID_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl NodeId {
    pub fn new() -> Self {
        Self(NODE_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
    }
}

impl Default for NodeId {
    fn default() -> Self {
        Self::new()
    }
}

/// Processing rate for a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessingRate {
    /// Audio rate (every sample).
    Audio,
    /// Control rate (once per block).
    Control,
    /// Event rate (on demand).
    Event,
}

/// Context passed to processors during processing.
pub struct ProcessContext<'a> {
    pub sample_rate: f64,
    pub block_size: usize,
    pub buffers: &'a mut BufferPool,
    pub time_samples: u64,
    pub tempo: f64,
    pub time_sig: (u8, u8),
}

/// Trait for audio processors.
pub trait Processor: Send {
    /// Process audio.
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]);

    /// Set a parameter by name.
    fn set_param(&mut self, name: &str, value: f32);

    /// Reset state (e.g., after voice steal).
    fn reset(&mut self);

    /// Get the processing rate.
    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }
}

/// A node in the signal graph.
pub struct SignalNode {
    pub id: NodeId,
    pub processor: Box<dyn Processor>,
    pub inputs: Vec<NodeId>,
    pub rate: ProcessingRate,
    /// Output buffer (filled during processing).
    output: Vec<f32>,
}

impl SignalNode {
    pub fn new(processor: Box<dyn Processor>, block_size: usize) -> Self {
        let rate = processor.rate();
        Self {
            id: NodeId::new(),
            processor,
            inputs: Vec::new(),
            rate,
            output: vec![0.0; block_size],
        }
    }

    pub fn add_input(&mut self, input: NodeId) {
        if !self.inputs.contains(&input) {
            self.inputs.push(input);
        }
    }

    pub fn output(&self) -> &[f32] {
        &self.output
    }
}

/// The signal graph.
pub struct SignalGraph {
    nodes: HashMap<NodeId, SignalNode>,
    /// Topologically sorted node order.
    topology: Vec<NodeId>,
    /// Output node (final mix point).
    output_node: Option<NodeId>,
    sample_rate: f64,
    block_size: usize,
    /// Pending node replacements for hot-swap.
    pending_replacements: Vec<(NodeId, Box<dyn Processor>)>,
}

impl SignalGraph {
    pub fn new(sample_rate: f64, block_size: usize) -> Self {
        Self {
            nodes: HashMap::new(),
            topology: Vec::new(),
            output_node: None,
            sample_rate,
            block_size,
            pending_replacements: Vec::new(),
        }
    }

    /// Add a node to the graph.
    pub fn add_node(&mut self, processor: Box<dyn Processor>) -> NodeId {
        let node = SignalNode::new(processor, self.block_size);
        let id = node.id;
        self.nodes.insert(id, node);
        self.rebuild_topology();
        id
    }

    /// Remove a node from the graph.
    pub fn remove_node(&mut self, id: NodeId) {
        self.nodes.remove(&id);
        // Remove references to this node
        for node in self.nodes.values_mut() {
            node.inputs.retain(|&input| input != id);
        }
        self.rebuild_topology();
    }

    /// Connect two nodes.
    pub fn connect(&mut self, from: NodeId, to: NodeId) {
        if let Some(node) = self.nodes.get_mut(&to) {
            node.add_input(from);
        }
        self.rebuild_topology();
    }

    /// Disconnect two nodes.
    pub fn disconnect(&mut self, from: NodeId, to: NodeId) {
        if let Some(node) = self.nodes.get_mut(&to) {
            node.inputs.retain(|&id| id != from);
        }
    }

    /// Set the output node.
    pub fn set_output(&mut self, id: NodeId) {
        self.output_node = Some(id);
    }

    /// Queue a node replacement for hot-swap.
    pub fn queue_replacement(&mut self, id: NodeId, processor: Box<dyn Processor>) {
        self.pending_replacements.push((id, processor));
    }

    /// Process the graph and return the output node's buffer.
    pub fn process(&mut self, ctx: &mut ProcessContext) -> Option<&[f32]> {
        // Apply pending replacements at block boundary
        for (id, processor) in self.pending_replacements.drain(..) {
            if let Some(node) = self.nodes.get_mut(&id) {
                node.processor = processor;
            }
        }

        // Clone topology to avoid borrow issues
        let topology = self.topology.clone();

        // Process nodes in topological order
        for &id in &topology {
            // Collect input buffer pointers before mutating
            let input_ids: Vec<NodeId> = self.nodes.get(&id)
                .map(|n| n.inputs.clone())
                .unwrap_or_default();

            // Gather input slices as raw pointers to work around borrow checker
            let input_ptrs: Vec<(*const f32, usize)> = input_ids.iter()
                .filter_map(|&input_id| self.nodes.get(&input_id))
                .map(|n| (n.output.as_ptr(), n.output.len()))
                .collect();

            // Process the node
            if let Some(node) = self.nodes.get_mut(&id) {
                // Reconstruct slices from pointers (safe because nodes HashMap is stable)
                let inputs: Vec<&[f32]> = input_ptrs.iter()
                    .map(|&(ptr, len)| unsafe { std::slice::from_raw_parts(ptr, len) })
                    .collect();

                node.processor.process(ctx, &inputs, &mut node.output);
            }
        }

        // Return output node's buffer
        self.output_node.and_then(|id| {
            self.nodes.get(&id).map(|n| n.output.as_slice())
        })
    }

    /// Rebuild topological sort after graph changes.
    fn rebuild_topology(&mut self) {
        // Simple topological sort using Kahn's algorithm
        let mut in_degree: HashMap<NodeId, usize> = HashMap::new();
        let mut edges: HashMap<NodeId, Vec<NodeId>> = HashMap::new();

        // Initialize
        for (&id, node) in &self.nodes {
            in_degree.entry(id).or_insert(0);
            for &input in &node.inputs {
                *in_degree.entry(id).or_insert(0) += 1;
                edges.entry(input).or_default().push(id);
            }
        }

        // Find nodes with no inputs
        let mut queue: Vec<NodeId> = in_degree
            .iter()
            .filter(|(_, &degree)| degree == 0)
            .map(|(&id, _)| id)
            .collect();

        let mut sorted = Vec::new();

        while let Some(id) = queue.pop() {
            sorted.push(id);
            if let Some(successors) = edges.get(&id) {
                for &succ in successors {
                    if let Some(degree) = in_degree.get_mut(&succ) {
                        *degree -= 1;
                        if *degree == 0 {
                            queue.push(succ);
                        }
                    }
                }
            }
        }

        self.topology = sorted;
    }

    /// Get a reference to a node.
    pub fn get_node(&self, id: NodeId) -> Option<&SignalNode> {
        self.nodes.get(&id)
    }

    /// Get a mutable reference to a node.
    pub fn get_node_mut(&mut self, id: NodeId) -> Option<&mut SignalNode> {
        self.nodes.get_mut(&id)
    }

    /// Get all node IDs.
    pub fn node_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes.keys().copied()
    }
}

/// A pass-through processor for testing.
pub struct PassThrough;

impl Processor for PassThrough {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if let Some(input) = inputs.first() {
            output.copy_from_slice(input);
        } else {
            output.fill(0.0);
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}
}

/// A constant value processor.
pub struct Constant {
    value: f32,
}

impl Constant {
    pub fn new(value: f32) -> Self {
        Self { value }
    }
}

impl Processor for Constant {
    fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        output.fill(self.value);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "value" {
            self.value = value;
        }
    }

    fn reset(&mut self) {}

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_node_id() {
        let id1 = NodeId::new();
        let id2 = NodeId::new();
        assert_ne!(id1, id2);
    }

    #[test]
    fn test_signal_graph_add_node() {
        let mut graph = SignalGraph::new(44100.0, 256);
        let id = graph.add_node(Box::new(Constant::new(1.0)));
        assert!(graph.get_node(id).is_some());
    }

    #[test]
    fn test_signal_graph_connect() {
        let mut graph = SignalGraph::new(44100.0, 256);
        let a = graph.add_node(Box::new(Constant::new(1.0)));
        let b = graph.add_node(Box::new(PassThrough));

        graph.connect(a, b);

        let node_b = graph.get_node(b).unwrap();
        assert!(node_b.inputs.contains(&a));
    }
}
