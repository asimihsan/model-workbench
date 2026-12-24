use std::collections::BTreeSet;

use super::{Catalog, PackageScope, decode, encode};

#[derive(Default)]
pub(super) struct Expected {
    pub masks: Vec<u16>,
    pub admitted: Vec<Catalog>,
    pub clashes: Vec<Catalog>,
}

fn closure(width: usize, mask: u16) -> [[bool; 4]; 4] {
    let mut reach = [[false; 4]; 4];
    for (from, row) in reach[..width].iter_mut().enumerate() {
        for (to, seen) in row[..width].iter_mut().enumerate() {
            *seen = mask & (1 << (from * width + to)) != 0;
        }
    }
    for via in 0..width {
        for from in 0..width {
            for to in 0..width {
                reach[from][to] |= reach[from][via] && reach[via][to];
            }
        }
    }
    reach
}

pub(super) fn enumerate(scope: PackageScope) -> Expected {
    let width = scope.packages;
    let mut expected = Expected::default();
    // Compute positive-length reachability independently from raw masks.
    let acyclic: Vec<_> = (0..(1u32 << (width * width)))
        .filter_map(|bits| {
            let mask = u16::try_from(bits).unwrap();
            let reached = closure(width, mask);
            (!(0..width).any(|job| reached[job][job])).then_some((mask, reached))
        })
        .collect();
    expected.masks = acyclic.iter().map(|(mask, _)| *mask).collect();
    for names in 0..scope.names.pow(width as u32) {
        let name = decode(names, scope.names, width);
        for versions in 0..scope.versions.pow(width as u32) {
            let version = decode(versions, scope.versions, width);
            if (0..width)
                .map(|job| (name[job], version[job]))
                .collect::<BTreeSet<_>>()
                .len()
                != width
            {
                continue;
            }
            for &(edges, reach) in &acyclic {
                let mut admissible = true;
                let mut clash = false;
                for (job, reachable) in reach[..width].iter().enumerate() {
                    let mut names_in_closure = BTreeSet::new();
                    for (target, &reaches_target) in reachable[..width].iter().enumerate() {
                        if (job == target || reaches_target)
                            && !names_in_closure.insert(name[target])
                        {
                            admissible = false;
                            break;
                        }
                        if reaches_target
                            && (0..width)
                                .any(|other| other != target && name[other] == name[target])
                        {
                            clash = true;
                        }
                    }
                    if !admissible {
                        break;
                    }
                }
                if admissible {
                    let catalog = Catalog {
                        names,
                        versions,
                        edges,
                    };
                    expected.admitted.push(catalog);
                    if clash {
                        expected.clashes.push(catalog);
                    }
                }
            }
        }
    }
    expected
}

pub(super) fn representatives(scope: PackageScope, catalogs: &[Catalog]) -> Vec<Catalog> {
    let width = scope.packages;
    catalogs
        .iter()
        .copied()
        .filter(|catalog| {
            let names = decode(catalog.names, scope.names, width);
            let versions = decode(catalog.versions, scope.versions, width);
            (1..width).all(|index| {
                (names[index - 1], versions[index - 1]) < (names[index], versions[index])
            })
        })
        .collect()
}

pub(super) fn expand(scope: PackageScope, catalogs: &[Catalog]) -> BTreeSet<Catalog> {
    let width = scope.packages;
    let permutations = permutations(width);
    let mut result = BTreeSet::new();
    for catalog in catalogs {
        for perm in &permutations {
            let names = decode(catalog.names, scope.names, width);
            let versions = decode(catalog.versions, scope.versions, width);
            let mut new_names = [0; 4];
            let mut new_versions = [0; 4];
            let mut new_edges = 0;
            for from in 0..width {
                new_names[perm[from]] = names[from];
                new_versions[perm[from]] = versions[from];
                for to in 0..width {
                    if catalog.edges & (1 << (from * width + to)) != 0 {
                        new_edges |= 1 << (perm[from] * width + perm[to]);
                    }
                }
            }
            assert!(
                result.insert(Catalog {
                    names: encode(&new_names[..width], scope.names),
                    versions: encode(&new_versions[..width], scope.versions),
                    edges: new_edges,
                }),
                "each labeled catalog must have exactly one representative and permutation"
            );
        }
    }
    result
}

fn permutations(width: usize) -> Vec<[usize; 4]> {
    fn walk(width: usize, index: usize, perm: &mut [usize; 4], result: &mut Vec<[usize; 4]>) {
        if index == width {
            result.push(*perm);
            return;
        }
        for choice in index..width {
            perm.swap(index, choice);
            walk(width, index + 1, perm, result);
            perm.swap(index, choice);
        }
    }
    let mut result = Vec::new();
    walk(width, 0, &mut [0, 1, 2, 3], &mut result);
    result
}
