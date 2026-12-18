//! How Windows sees the processors: packages, cores and their threads, caches, NUMA nodes and
//! processor groups, read from `GetLogicalProcessorInformationEx(RelationAll)`'s buffer
//! (Windows 7 and later), parsed here from its bytes as winnt.h lays the records out, so
//! fixtures test it.
//!
//! Windows 7 and 8 fill fewer fields: a core's efficiency class is 0 before Windows 10 (and on
//! every processor without two kinds of cores), dies come with Windows 10, modules with Windows
//! 11; Windows 7's cache and NUMA records have no group count (one group mask, read as one).

/// A logical processor, as Windows numbers it: its group and its number in the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lp {
    pub group: u16,
    pub number: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Core {
    /// Windows' `LTP_PC_SMT`: the core runs more than one thread.
    pub smt: bool,
    /// Higher is faster (performance cores); all equal on most processors.
    pub efficiency: u8,
    pub threads: Vec<Lp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheKind {
    Unified,
    Instruction,
    Data,
    Trace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cache {
    pub level: u8,
    pub kind: CacheKind,
    /// Bytes.
    pub size: u32,
    pub line: u16,
    /// Ways; 0xFF is fully associative.
    pub ways: u8,
    /// The logical processors that share it.
    pub shared: Vec<Lp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numa {
    pub node: u32,
    pub lps: Vec<Lp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub max: u8,
    pub active: u8,
}

/// Everything `GetLogicalProcessorInformationEx` told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topology {
    pub packages: Vec<Vec<Lp>>,
    pub cores: Vec<Core>,
    pub caches: Vec<Cache>,
    pub numa: Vec<Numa>,
    pub groups: Vec<Group>,
    pub max_groups: u16,
    /// Dies (Windows 10 on) and modules (Windows 11 on); None when Windows doesn't report them.
    pub dies: Option<usize>,
    pub modules: Option<usize>,
}

impl Topology {
    pub fn threads(&self) -> usize {
        self.cores.iter().map(|c| c.threads.len()).sum()
    }

    /// The efficiency classes the cores have, highest (fastest) first.
    pub fn classes(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.cores.iter().map(|c| c.efficiency).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.dedup();
        v
    }

    /// Whether the processor has cores of more than one kind (performance and efficient).
    pub fn hybrid(&self) -> bool {
        self.classes().len() > 1
    }

    /// The core logical processor `lp` belongs to.
    pub fn core_of(&self, lp: Lp) -> Option<usize> {
        self.cores.iter().position(|c| c.threads.contains(&lp))
    }
}

fn u8_at(b: &[u8], o: usize) -> Option<u8> {
    b.get(o).copied()
}

pub(crate) fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

pub(crate) fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn mask_at(b: &[u8], o: usize, ptr: usize) -> Option<u64> {
    if ptr == 8 {
        Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
    } else {
        u32_at(b, o).map(u64::from)
    }
}

/// `count` GROUP_AFFINITY records from `o` (KAFFINITY, then the group, then 3 reserved words).
fn affinities(b: &[u8], o: usize, count: usize, ptr: usize) -> Option<Vec<Lp>> {
    let size = ptr + 8;
    let mut out = Vec::new();
    for k in 0..count {
        let at = o + k * size;
        let mask = mask_at(b, at, ptr)?;
        let group = u16_at(b, at + ptr)?;
        for bit in 0..(ptr * 8) {
            if mask & (1u64 << bit) != 0 {
                out.push(Lp {
                    group,
                    number: bit as u8,
                });
            }
        }
    }
    Some(out)
}

/// Parses the buffer; `ptr` is the size of a pointer in the process that read it (8 for a
/// 64-bit build, 4 for a 32-bit one). None if a record is cut short.
pub fn parse(b: &[u8], ptr: usize) -> Option<Topology> {
    let mut t = Topology::default();
    let (mut dies, mut modules) = (0, 0);
    let mut o = 0;
    while o + 8 <= b.len() {
        let rel = u32_at(b, o)?;
        let size = u32_at(b, o + 4)? as usize;
        if size < 8 || o + size > b.len() {
            return None;
        }
        let e = &b[o..o + size];
        match rel {
            // RelationProcessorCore, Package, Die, Module: PROCESSOR_RELATIONSHIP.
            0 | 3 | 5 | 7 => {
                let flags = u8_at(e, 8)?;
                let efficiency = u8_at(e, 9)?;
                let count = u16_at(e, 30)?.max(1) as usize;
                let lps = affinities(e, 32, count, ptr)?;
                match rel {
                    0 => t.cores.push(Core {
                        smt: flags & 1 != 0,
                        efficiency,
                        threads: lps,
                    }),
                    3 => t.packages.push(lps),
                    5 => dies += 1,
                    _ => modules += 1,
                }
            }
            // RelationNumaNode (and NumaNodeEx): NUMA_NODE_RELATIONSHIP.
            1 | 6 => {
                let node = u32_at(e, 8)?;
                let count = u16_at(e, 30)?.max(1) as usize;
                let lps = affinities(e, 32, count, ptr)?;
                if !t.numa.iter().any(|n| n.node == node) {
                    t.numa.push(Numa { node, lps });
                }
            }
            // RelationCache: CACHE_RELATIONSHIP.
            2 => {
                let kind = match u32_at(e, 16)? {
                    0 => CacheKind::Unified,
                    1 => CacheKind::Instruction,
                    2 => CacheKind::Data,
                    _ => CacheKind::Trace,
                };
                let count = u16_at(e, 38)?.max(1) as usize;
                t.caches.push(Cache {
                    level: u8_at(e, 8)?,
                    ways: u8_at(e, 9)?,
                    line: u16_at(e, 10)?,
                    size: u32_at(e, 12)?,
                    kind,
                    shared: affinities(e, 40, count, ptr)?,
                });
            }
            // RelationGroup: GROUP_RELATIONSHIP and its PROCESSOR_GROUP_INFO records.
            4 => {
                t.max_groups = u16_at(e, 8)?;
                let active = u16_at(e, 10)? as usize;
                let rec = 40 + ptr;
                for k in 0..active {
                    let at = 32 + k * rec;
                    t.groups.push(Group {
                        max: u8_at(e, at)?,
                        active: u8_at(e, at + 1)?,
                    });
                }
            }
            _ => {}
        }
        o += size;
    }
    t.dies = (dies > 0).then_some(dies);
    t.modules = (modules > 0).then_some(modules);
    Some(t)
}
