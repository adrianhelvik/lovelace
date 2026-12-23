//! Rhythm and intonation come from small decision trees. Each asks a few
//! yes or no questions about a sound and its neighbours, then adds a nudge.

struct Node {
    feature: u8,
    /// Bit 0 sends an unknown value left. Bit 1 marks a set of categories.
    flags: u8,
    threshold: f32,
    value: f32,
    left: u16,
    right: u16,
}

pub struct Forest {
    baseline: f32,
    roots: Vec<u32>,
    nodes: Vec<Node>,
    sets: Vec<u128>,
}

const LEAF: u8 = 255;

impl Forest {
    pub fn read(byte: &mut impl FnMut() -> Option<u8>) -> Option<Self> {
        fn bytes<const N: usize>(byte: &mut impl FnMut() -> Option<u8>) -> Option<[u8; N]> {
            let mut out = [0; N];
            for b in &mut out {
                *b = byte()?;
            }
            Some(out)
        }
        let baseline = f32::from_le_bytes(bytes(byte)?);
        let mut sizes = [0; 3];
        for size in &mut sizes {
            *size = u32::from_le_bytes(bytes(byte)?) as usize;
        }
        let [trees, count, categories] = sizes;
        if trees > 4096 || count > 65_536 || categories > 65_536 {
            return None;
        }
        let mut roots = Vec::with_capacity(trees);
        for _ in 0..trees {
            roots.push(u32::from_le_bytes(bytes(byte)?));
        }
        let mut nodes = Vec::with_capacity(count);
        for i in 0..count {
            let node = Node {
                feature: byte()?,
                flags: byte()?,
                threshold: f32::from_le_bytes(bytes(byte)?),
                value: f32::from_le_bytes(bytes(byte)?),
                left: u16::from_le_bytes(bytes(byte)?),
                right: u16::from_le_bytes(bytes(byte)?),
            };
            // Children always follow their parent, so a walk must end.
            let ahead = |child: u16| usize::from(child) > i && usize::from(child) < count;
            if node.feature != LEAF && !(ahead(node.left) && ahead(node.right)) {
                return None;
            }
            nodes.push(node);
        }
        let mut sets = Vec::with_capacity(categories);
        for _ in 0..categories {
            sets.push(u128::from_le_bytes(bytes(byte)?));
        }
        let sound = roots.iter().all(|&r| (r as usize) < count)
            && nodes.iter().all(|n| {
                n.feature == LEAF || n.flags & 2 == 0 || (n.threshold as usize) < sets.len()
            });
        sound.then_some(Self {
            baseline,
            roots,
            nodes,
            sets,
        })
    }

    /// NaN stands for a value that doesn't apply to this sound.
    pub fn predict(&self, features: &[f32]) -> f32 {
        let mut sum = self.baseline;
        for &root in &self.roots {
            let mut node = &self.nodes[root as usize];
            while node.feature != LEAF {
                let value = features[usize::from(node.feature)];
                let left = if value.is_nan() {
                    node.flags & 1 != 0
                } else if node.flags & 2 != 0 {
                    self.sets[node.threshold as usize] >> value as u32 & 1 != 0
                } else {
                    value <= node.threshold
                };
                node = &self.nodes[usize::from(if left { node.left } else { node.right })];
            }
            sum += node.value;
        }
        sum
    }
}
