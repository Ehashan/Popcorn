//! Decides which episodes belong to the same show. Pure, no I/O.
//!
//! The name in the file is the main clue. Folders settle the rest: seasons
//! side by side in one folder are one show even if their files are named
//! differently, and two shows that only share a name stay apart.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::group::{normalize, Identity};
use super::names::split_title;
use super::parse::is_season_folder;

/// One show, with the positions of its episodes in the list that was given.
#[derive(Debug, PartialEq, Eq)]
pub struct Show {
    pub name_key: String,
    pub title: String,
    pub year: Option<u16>,
    pub items: Vec<usize>,
}

/// Release years of one show can differ by one between countries.
const SAME_YEAR: u16 = 1;

#[derive(Debug)]
struct Name {
    title: String,
    count: usize,
}

/// Episodes known to be one show so far, and the clues they carry.
#[derive(Debug, Default)]
struct Cluster {
    names: BTreeMap<String, Name>,
    years: BTreeSet<u16>,
    episodes: BTreeSet<(u32, u32)>,
    items: Vec<usize>,
}

impl Cluster {
    fn add(&mut self, item: usize, identity: &Identity) {
        self.names
            .entry(identity.name_key.clone())
            .or_insert_with(|| Name {
                title: identity.title.clone(),
                count: 0,
            })
            .count += 1;
        self.years.extend(identity.year);
        self.episodes.extend(identity.season.zip(identity.episode));
        self.items.push(item);
    }

    fn absorb(&mut self, other: Self) {
        for (key, name) in other.names {
            self.names
                .entry(key)
                .and_modify(|mine| mine.count += name.count)
                .or_insert(name);
        }
        self.years.extend(other.years);
        self.episodes.extend(other.episodes);
        self.items.extend(other.items);
    }

    fn shares_name(&self, other: &Self) -> bool {
        self.names.keys().any(|key| other.names.contains_key(key))
    }

    fn overlaps(&self, other: &Self) -> bool {
        !self.episodes.is_disjoint(&other.episodes)
    }

    /// The same episode twice is usually a second copy. It is a different show
    /// if the years or the rest of the names disagree as well.
    fn is_another_show(&self, other: &Self) -> bool {
        self.overlaps(other) && (self.years_disagree(other) || self.names_disagree(other))
    }

    fn years_disagree(&self, other: &Self) -> bool {
        !self.years.is_empty()
            && !other.years.is_empty()
            && !self
                .years
                .iter()
                .any(|a| other.years.iter().any(|b| a.abs_diff(*b) <= SAME_YEAR))
    }

    /// Both go by a name that the other one never uses.
    fn names_disagree(&self, other: &Self) -> bool {
        let only = |a: &Self, b: &Self| a.names.keys().any(|key| !b.names.contains_key(key));
        only(self, other) && only(other, self)
    }

    /// `Show` and `Show Classic`, in seasons next to each other.
    fn continues(&self, other: &Self) -> bool {
        let related = self
            .names
            .keys()
            .any(|a| other.names.keys().any(|b| starts_like(a, b)));
        related && !self.overlaps(other)
    }

    /// The most used name, the shorter one if that is a tie.
    fn main_name(&self) -> Option<(&String, &Name)> {
        self.best_name(|_| true)
    }

    fn best_name(&self, allowed: impl Fn(&str) -> bool) -> Option<(&String, &Name)> {
        self.names
            .iter()
            .filter(|(key, _)| allowed(key))
            .min_by_key(|(key, name)| (std::cmp::Reverse(name.count), key.len()))
    }
}

/// One name begins with all the words of the other.
fn starts_like(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    long.strip_prefix(short)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// The folder holding the season folders, if the file is in one of those.
fn seasons_parent(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    let name = folder.file_name()?.to_str()?;
    is_season_folder(name).then(|| folder.parent().map(Path::to_path_buf))?
}

/// `episodes` are in path order, so the same library always gives the same shows.
pub fn find_shows(episodes: &[(Identity, &Path)]) -> Vec<Show> {
    let found = join_by_name(join_by_folder(join_neighbours(episodes), episodes));
    name_shows(found)
}

/// First step: seasons that are side by side.
fn join_neighbours(episodes: &[(Identity, &Path)]) -> Vec<Cluster> {
    // Files of one folder that agree on name and year always belong together.
    type Key<'a> = (Option<&'a Path>, &'a str, Option<u16>);
    let mut order: Vec<Key<'_>> = Vec::new();
    let mut folders: HashMap<Key<'_>, Cluster> = HashMap::new();
    for (item, (identity, path)) in episodes.iter().enumerate() {
        let key = (path.parent(), identity.name_key.as_str(), identity.year);
        folders
            .entry(key)
            .or_insert_with(|| {
                order.push(key);
                Cluster::default()
            })
            .add(item, identity);
    }

    let mut result: Vec<Cluster> = Vec::new();
    let mut beside: HashMap<PathBuf, Vec<usize>> = HashMap::new();
    for key in order {
        let Some(cluster) = folders.remove(&key) else {
            continue;
        };
        let parent = cluster
            .items
            .first()
            .and_then(|item| seasons_parent(episodes[*item].1));
        let Some(parent) = parent else {
            result.push(cluster);
            continue;
        };
        let neighbours = beside.entry(parent).or_default();
        let same = neighbours.iter().copied().find(|&index| {
            let other = &result[index];
            if cluster.shares_name(other) {
                !cluster.is_another_show(other)
            } else {
                cluster.continues(other)
            }
        });
        if let Some(index) = same {
            result[index].absorb(cluster);
        } else {
            neighbours.push(result.len());
            result.push(cluster);
        }
    }
    result
}

/// Second step: a file named only `Show`, in the folder `Spin-off` that holds
/// `Show Spin-off`.
fn join_by_folder(clusters: Vec<Cluster>, episodes: &[(Identity, &Path)]) -> Vec<Cluster> {
    let mut owners: HashMap<&str, usize> = HashMap::new();
    for (index, cluster) in clusters.iter().enumerate() {
        for key in cluster.names.keys() {
            owners.entry(key).or_insert(index);
        }
    }
    let home = |index: usize, cluster: &Cluster| -> Option<usize> {
        let (name, _) = cluster.main_name().filter(|_| cluster.names.len() == 1)?;
        let (_, path) = episodes.get(*cluster.items.first()?)?;
        path.ancestors()
            .skip(1)
            .filter_map(|folder| folder.file_name()?.to_str())
            .map(|folder| normalize(&format!("{name} {}", split_title(folder).0)))
            .find_map(|full| owners.get(full.as_str()).copied())
            .filter(|&owner| owner != index && !cluster.years_disagree(&clusters[owner]))
    };
    let homes: Vec<_> = clusters
        .iter()
        .enumerate()
        .map(|(index, cluster)| home(index, cluster))
        .collect();
    let mut result: Vec<Option<Cluster>> = clusters.into_iter().map(Some).collect();
    for (index, owner) in homes.iter().enumerate() {
        // Its owner stays where it is, so that nothing moves in a circle.
        let Some(owner) = owner.filter(|&owner| homes[owner].is_none()) else {
            continue;
        };
        if let Some(mut cluster) = result[index].take() {
            if let Some(other) = &mut result[owner] {
                // Its vague name must not pull in the show that really has it.
                cluster.names.clear();
                other.absorb(cluster);
            }
        }
    }
    result.into_iter().flatten().collect()
}

/// Third step: the same name in different places.
fn join_by_name(mut clusters: Vec<Cluster>) -> Vec<Cluster> {
    // Those with the most clues first, so that they are compared with each
    // other before anything vague joins one of them.
    clusters.sort_by_key(|c| std::cmp::Reverse((c.names.len() + c.years.len(), c.items.len())));
    let mut result: Vec<Option<Cluster>> = Vec::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for mut cluster in clusters {
        let candidates: BTreeSet<usize> = cluster
            .names
            .keys()
            .filter_map(|key| by_name.get(key))
            .flatten()
            .copied()
            .collect();
        for index in candidates {
            if result[index]
                .as_ref()
                .is_some_and(|other| !cluster.is_another_show(other))
            {
                if let Some(other) = result[index].take() {
                    cluster.absorb(other);
                }
            }
        }
        for key in cluster.names.keys() {
            by_name.entry(key.clone()).or_default().push(result.len());
        }
        result.push(Some(cluster));
    }
    let mut result: Vec<_> = result.into_iter().flatten().collect();
    for cluster in &mut result {
        cluster.items.sort_unstable();
    }
    result.sort_by_key(|cluster| cluster.items.first().copied());
    result
}

/// Shows that share a name get a year or their longer name, so that each has a
/// key of its own and TMDB can tell them apart.
fn name_shows(clusters: Vec<Cluster>) -> Vec<Show> {
    let mut uses: HashMap<String, usize> = HashMap::new();
    for (key, _) in clusters.iter().filter_map(Cluster::main_name) {
        *uses.entry(key.clone()).or_default() += 1;
    }
    let mut taken = HashSet::new();
    clusters
        .into_iter()
        .filter_map(|cluster| {
            let (main_key, main) = cluster.main_name()?;
            let year = cluster.years.first().copied();
            let shared = uses.get(main_key).is_some_and(|count| *count > 1);
            let (key, name) = match year {
                Some(year) if shared => (format!("{main_key} {year}"), main),
                None if shared => cluster
                    .best_name(|key| key != main_key)
                    .map_or((main_key.clone(), main), |(key, name)| (key.clone(), name)),
                _ => (main_key.clone(), main),
            };
            let mut name_key = key.clone();
            let mut number = 2;
            while !taken.insert(name_key.clone()) {
                name_key = format!("{key} #{number}");
                number += 1;
            }
            Some(Show {
                name_key,
                title: name.title.clone(),
                year,
                items: cluster.items,
            })
        })
        .collect()
}
