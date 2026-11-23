//! A new engine takes over the running state of the engine it replaces.
//!
//! While a song plays, an edit can bring a new mix program. The new engine
//! must play on from the sound the old one was making: an echo keeps
//! ringing, a duck keeps holding, an LFO keeps its phase. So every node of
//! the new graph, every effect of its chains and of its master chain, and
//! every modulation source finds its counterpart in the old engine and
//! copies its state, see [`Processor::copy_state_from`].
//!
//! Finding the counterparts allocates, so it runs where the new engine is
//! built: [`Layout::of`] describes an engine, and [`HandOver::between`]
//! pairs two layouts. The copy itself, [`AudioEngine::adopt_state`], only
//! reads the pairs, so the audio thread can run it.
//!
//! A node is found in three ways, the first that matches wins:
//!
//! 1. By name. A track's input, effects and output, and a bus's sums,
//!    effects and outputs carry the name of their track or bus.
//! 2. By shape: its kind and the shape of every node that feeds it, back to
//!    the named nodes. Two nodes of one shape pair in the order they were
//!    built.
//! 3. By its kind and the named nodes nearest upstream of it. A duck keeps
//!    its envelope when a track it hears gains its first effect.
//!
//! Effects in a chain pair with the nearest effect of the same kind in the
//! old chain, so a removed, added or moved effect leaves the others their
//! state.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};

use super::graph::{NodeId, Processor};
use super::stereo::StereoFxNode;
use super::AudioEngine;

/// One node of an engine's graph, as [`HandOver::between`] needs it.
#[derive(Clone, Debug)]
struct NodeEntry {
    id: NodeId,
    kind: &'static str,
    name: Option<String>,
    /// The node's kind and the shapes of its inputs, back to named nodes.
    shape: u64,
    /// The node's kind and the names of the nearest named nodes upstream.
    near: u64,
    /// The kind of each effect, when the node runs a stereo chain.
    chain: Option<Vec<&'static str>>,
}

/// What an engine holds that carries state from block to block, without
/// the state itself.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    nodes: Vec<NodeEntry>,
    master: Vec<&'static str>,
    sources: Vec<String>,
}

/// Which state of an old engine each part of a new engine takes over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HandOver {
    /// `(old node, new node)`.
    nodes: Vec<(NodeId, NodeId)>,
    /// Nodes that run a stereo chain.
    chains: Vec<ChainHandOver>,
    /// `(old position, new position)` in the master chain.
    master: Vec<(usize, usize)>,
    /// Modulation sources, which the two engines name alike.
    sources: Vec<String>,
}

/// A node of the old engine and the node of the new engine that takes over
/// its stereo chain.
#[derive(Clone, Debug, PartialEq)]
struct ChainHandOver {
    old: NodeId,
    new: NodeId,
    /// `(old position, new position)` of each effect in the chain.
    effects: Vec<(usize, usize)>,
}

fn hash_of(value: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// The kind of a processor, as the layout records it.
fn kind_of(processor: &dyn Processor) -> &'static str {
    processor.debug_name()
}

/// For each effect of `new`, the nearest effect of the same kind in `old`
/// that no other effect took: `(old position, new position)`.
pub fn chain_pairs(old: &[&'static str], new: &[&'static str]) -> Vec<(usize, usize)> {
    let mut taken = vec![false; old.len()];
    let mut pairs = Vec::new();
    for (to, kind) in new.iter().enumerate() {
        let nearest = (0..old.len()).filter(|&i| !taken[i] && old[i] == *kind).min_by_key(|&i| i.abs_diff(to));
        if let Some(from) = nearest {
            taken[from] = true;
            pairs.push((from, to));
        }
    }
    pairs
}

impl Layout {
    /// Describe `engine`. It allocates, so it runs off the audio thread.
    pub fn of(engine: &AudioEngine) -> Self {
        let names = node_names(engine);
        let graph = &engine.graph;
        let mut shape: HashMap<NodeId, u64> = HashMap::new();
        let mut near: HashMap<NodeId, BTreeSet<String>> = HashMap::new();
        let mut nodes = Vec::new();
        for &id in graph.topology() {
            let Some(node) = graph.get_node(id) else { continue };
            let kind = kind_of(node.processor.as_ref());
            let name = names.get(&id).cloned();
            let (node_shape, upstream) = match &name {
                Some(name) => (hash_of(("named", kind, name)), BTreeSet::from([name.clone()])),
                None => {
                    let inputs: Vec<u64> = node.inputs.iter().map(|i| shape.get(i).copied().unwrap_or(0)).collect();
                    let upstream = node.inputs.iter().filter_map(|i| near.get(i)).flatten().cloned().collect();
                    (hash_of((kind, inputs)), upstream)
                }
            };
            let chain = node
                .processor
                .as_any()
                .and_then(|p| p.downcast_ref::<StereoFxNode>())
                .map(|fx| fx.chain().processors().iter().map(|p| kind_of(p.as_ref())).collect());
            nodes.push(NodeEntry { id, kind, near: hash_of((kind, &upstream)), name, shape: node_shape, chain });
            shape.insert(id, node_shape);
            near.insert(id, upstream);
        }
        Self {
            nodes,
            master: engine.master_effects.iter().map(|p| kind_of(p.as_ref())).collect(),
            sources: engine.mod_registry.source_names().map(str::to_string).collect(),
        }
    }
}

/// The name of each node that belongs to a named track or bus. A node with
/// several roles keeps the first: effects, then outputs, then inputs.
fn node_names(engine: &AudioEngine) -> HashMap<NodeId, String> {
    let mut names = HashMap::new();
    let mut name = |id: Option<NodeId>, text: String| {
        if let Some(id) = id {
            names.entry(id).or_insert(text);
        }
    };
    for track in &engine.tracks {
        let Some(track_name) = track.name.as_deref() else { continue };
        for (i, &fx) in track.effect_nodes.iter().enumerate() {
            name(Some(fx), format!("track {track_name} effects {i}"));
        }
        name(track.track_output_node, format!("track {track_name} output"));
        name(track.synth_output_node, format!("track {track_name} synth"));
        name(track.voice_node, format!("track {track_name} input"));
        for (i, &send) in track.bus_send_gain_nodes.iter().enumerate() {
            name(Some(send), format!("track {track_name} send {i}"));
        }
    }
    for (bus_name, bus) in engine.graph.bus_entries() {
        name(bus.effect_chain_head, format!("bus {bus_name} effects"));
        name(bus.effect_chain_head_r, format!("bus {bus_name} effects right"));
        name(bus.effect_chain, format!("bus {bus_name} output"));
        name(bus.effect_chain_r, format!("bus {bus_name} output right"));
        name(Some(bus.summing_node), format!("bus {bus_name} sum"));
        name(Some(bus.summing_node_r), format!("bus {bus_name} sum right"));
    }
    names
}

impl HandOver {
    /// Pair each part of the engine `new` describes with its counterpart in
    /// the engine `old` describes. It allocates, so it runs off the audio
    /// thread.
    pub fn between(old: &Layout, new: &Layout) -> Self {
        let mut taken: HashSet<NodeId> = HashSet::new();
        let mut paired: Vec<(&NodeEntry, &NodeEntry)> = Vec::new();
        let mut left: Vec<&NodeEntry> = Vec::new();

        let named: HashMap<(&str, &str), &NodeEntry> =
            old.nodes.iter().filter_map(|n| Some(((n.kind, n.name.as_deref()?), n))).collect();
        for n in &new.nodes {
            match n.name.as_deref().and_then(|name| named.get(&(n.kind, name))) {
                Some(o) if taken.insert(o.id) => paired.push((o, n)),
                _ => left.push(n),
            }
        }
        let keys: [fn(&NodeEntry) -> u64; 2] = [|n| n.shape, |n| n.near];
        for key in keys {
            let mut by_key: HashMap<u64, VecDeque<&NodeEntry>> = HashMap::new();
            for o in old.nodes.iter().filter(|o| o.name.is_none() && !taken.contains(&o.id)) {
                by_key.entry(key(o)).or_default().push_back(o);
            }
            let mut still = Vec::new();
            for n in left {
                let found = if n.name.is_none() { by_key.get_mut(&key(n)).and_then(|q| q.pop_front()) } else { None };
                match found {
                    Some(o) => {
                        taken.insert(o.id);
                        paired.push((o, n));
                    }
                    None => still.push(n),
                }
            }
            left = still;
        }

        let mut hand_over = HandOver {
            master: chain_pairs(&old.master, &new.master),
            sources: new.sources.iter().filter(|s| old.sources.contains(s)).cloned().collect(),
            ..Default::default()
        };
        for (o, n) in paired {
            match (&o.chain, &n.chain) {
                (Some(oc), Some(nc)) => {
                    hand_over.chains.push(ChainHandOver { old: o.id, new: n.id, effects: chain_pairs(oc, nc) })
                }
                _ => hand_over.nodes.push((o.id, n.id)),
            }
        }
        hand_over
    }

    /// How many nodes, chains and master effects take over a state.
    pub fn len(&self) -> usize {
        self.nodes.len() + self.chains.len() + self.master.len() + self.sources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// What [`AudioEngine::adopt_state`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adopted {
    /// Processors that took over the state of their counterpart.
    pub copied: usize,
    /// Processors whose counterpart was found, but that took nothing over:
    /// they hold no state, or their state does not fit.
    pub refused: usize,
}

impl Adopted {
    fn count(&mut self, copied: bool) {
        if copied {
            self.copied += 1;
        } else {
            self.refused += 1;
        }
    }
}

impl AudioEngine {
    /// Take over the running state of `old`, the engine this one replaces,
    /// as `hand_over` pairs them. It neither allocates nor frees, so the
    /// audio thread can run it. A pair whose node is missing is skipped.
    ///
    /// `old` plays at most `frames` more frames before it is dropped, such
    /// as while it fades out. A processor with long buffers moves them over
    /// and leaves `old` only what it reads in that time, see
    /// [`Processor::take_state_from`].
    pub fn adopt_state(&mut self, old: &mut AudioEngine, hand_over: &HandOver, frames: usize) -> Adopted {
        let mut adopted = Adopted::default();
        for &(from, to) in &hand_over.nodes {
            let Some(from) = old.graph.get_node_mut(from) else { continue };
            let Some(to) = self.graph.get_node_mut(to) else { continue };
            adopted.count(to.processor.take_state_from(from.processor.as_mut(), frames));
            from.processor.hand_values_to(to.processor.as_mut());
        }
        for chain in &hand_over.chains {
            let from = old.graph.get_node_mut(chain.old).and_then(|n| n.processor.as_any_mut()).and_then(|p| p.downcast_mut::<StereoFxNode>());
            let to = self.graph.get_node_mut(chain.new).and_then(|n| n.processor.as_any_mut()).and_then(|p| p.downcast_mut::<StereoFxNode>());
            let (Some(from), Some(to)) = (from, to) else { continue };
            to.copy_strip_from(from);
            for &(f, t) in &chain.effects {
                let (Some(f), Some(t)) = (from.chain_mut().processors_mut().get_mut(f), to.chain_mut().processors_mut().get_mut(t)) else { continue };
                adopted.count(t.take_state_from(f.as_mut(), frames));
                f.hand_values_to(t.as_mut());
            }
        }
        for &(f, t) in &hand_over.master {
            let (Some(f), Some(t)) = (old.master_effects.get_mut(f), self.master_effects.get_mut(t)) else { continue };
            adopted.count(t.take_state_from(f.as_mut(), frames));
            f.hand_values_to(t.as_mut());
        }
        for name in &hand_over.sources {
            adopted.count(self.mod_registry.copy_source_state(&old.mod_registry, name));
        }
        self.master_out = old.master_out;
        self.quiet_frames = old.quiet_frames;
        adopted
    }
}

