// SPDX-License-Identifier: MIT
//! A function's flow made one that WebAssembly can say: there are only blocks within each other, and loops with one way in.
//!
//! Where a loop has more ways in, as one whose body is entered again behind a call, all of them go to a place of its own at
//! the loop's begin, which goes on by a number that says where to.

/// What stands at a place in the flow.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// One of the function's blocks, by its number. Where it goes to are its edges, in its own order.
    Block(usize),
    /// Set a chooser's number, and go there.
    Set { chooser: usize, number: u32 },
    /// Go to the edge its number says.
    Choose,
}

#[derive(Default)]
pub struct Flow {
    pub nodes: Vec<Node>,
    pub edges: Vec<Vec<usize>>,
    /// The places in an order where everything comes after what leads to it, but for the ways back.
    pub order: Vec<usize>,
    /// Where each place is in `order`.
    pub at: Vec<usize>,
    /// The nearest place every way to this one goes by.
    pub over: Vec<usize>,
    /// Whether it begins a loop.
    pub begins: Vec<bool>,
    /// How many ways lead to it that do not go back.
    pub ways: Vec<u32>,
}

const NONE: usize = usize::MAX;

impl Flow {
    /// Of blocks with these edges; the first one is where it begins.
    pub fn new(edges: Vec<Vec<usize>>) -> Flow {
        let mut f = Flow {
            nodes: (0..edges.len()).map(Node::Block).collect(),
            edges,
            ..Flow::default()
        };
        f.straighten();
        f.sort();
        f
    }

    fn straighten(&mut self) {
        // Parts of the flow to look at: their places, and the one that is their begin and is left out.
        let mut parts = vec![((0..self.nodes.len()).collect::<Vec<_>>(), NONE)];
        while let Some((part, begin)) = parts.pop() {
            for circle in self.circles(&part, begin) {
                let mut inside = vec![false; self.nodes.len()];
                circle.iter().for_each(|&n| inside[n] = true);
                let mut entered = vec![false; self.nodes.len()];
                for (from, edges) in self.edges.iter().enumerate() {
                    if !inside[from] {
                        edges.iter().for_each(|&to| entered[to] |= inside[to]);
                    }
                }
                // (In their order, so that the result is the same each time.)
                let ways: Vec<usize> = circle.iter().copied().filter(|&n| entered[n]).collect();
                let mut circle = circle;
                let begin = match ways[..] {
                    [one] => one,
                    // (Of a circle nothing leads to: it never runs.)
                    [] => circle[0],
                    _ => {
                        let first = self.nodes.len();
                        self.choose(&ways);
                        // (Of what was made, what goes to the loop from within is in it.)
                        let made = first..self.nodes.len();
                        let of = |n: usize| match self.nodes[n] {
                            Node::Set { .. } => self.from(n).is_some_and(|from| inside[from]),
                            _ => true,
                        };
                        let more: Vec<usize> = made.filter(|&n| of(n)).collect();
                        circle.extend(more);
                        first
                    }
                };
                parts.push((circle, begin));
            }
        }
    }

    /// The only place that goes to `n`.
    fn from(&self, n: usize) -> Option<usize> {
        self.edges.iter().position(|e| e.contains(&n))
    }

    /// All ways to one of `ways` go by a new place.
    fn choose(&mut self, ways: &[usize]) {
        let chooser = self.nodes.len();
        self.nodes.push(Node::Choose);
        self.edges.push(ways.to_vec());
        for from in 0..chooser {
            for i in 0..self.edges[from].len() {
                let Some(number) = ways.iter().position(|&w| w == self.edges[from][i]) else {
                    continue;
                };
                let set = self.nodes.len();
                self.nodes.push(Node::Set {
                    chooser,
                    number: number as u32,
                });
                self.edges.push(vec![chooser]);
                self.edges[from][i] = set;
            }
        }
    }

    /// The largest sets of places in `part` that lead to each other, without `begin` (Tarjan's).
    fn circles(&self, part: &[usize], begin: usize) -> Vec<Vec<usize>> {
        let mut inside = vec![false; self.nodes.len()];
        part.iter().for_each(|&n| inside[n] = true);
        if begin != NONE {
            inside[begin] = false;
        }
        let mut found = vec![NONE; self.nodes.len()];
        let mut low = vec![0; self.nodes.len()];
        let mut waits = vec![false; self.nodes.len()];
        let (mut stack, mut count, mut circles) = (Vec::new(), 0, Vec::new());
        for &root in part {
            if !inside[root] || found[root] != NONE {
                continue;
            }
            let mut path = vec![(root, 0)];
            while let Some(&mut (n, ref mut next)) = path.last_mut() {
                if *next == 0 {
                    (found[n], low[n]) = (count, count);
                    count += 1;
                    stack.push(n);
                    waits[n] = true;
                }
                if let Some(&to) = self.edges[n].get(*next) {
                    *next += 1;
                    if !inside[to] {
                        continue;
                    }
                    if found[to] == NONE {
                        path.push((to, 0));
                    } else if waits[to] {
                        low[n] = low[n].min(found[to]);
                    }
                    continue;
                }
                path.pop();
                if let Some(&(over, _)) = path.last() {
                    low[over] = low[over].min(low[n]);
                }
                if low[n] == found[n] {
                    let at = stack.iter().rposition(|&s| s == n).expect("it is there");
                    let mut circle = stack.split_off(at);
                    circle.iter().for_each(|&c| waits[c] = false);
                    if circle.len() > 1 || self.edges[n].contains(&n) {
                        circle.sort_unstable();
                        circles.push(circle);
                    }
                }
            }
        }
        circles
    }

    /// The order, who is over whom (Cooper, Harvey and Kennedy's way), and the loops.
    fn sort(&mut self) {
        let count = self.nodes.len();
        let mut seen = vec![false; count];
        let mut path = vec![(0, 0)];
        seen[0] = true;
        while let Some(&mut (n, ref mut next)) = path.last_mut() {
            // (The last edge first: so the first one comes next in the end.)
            let edges = &self.edges[n];
            if *next < edges.len() {
                let to = edges[edges.len() - 1 - *next];
                *next += 1;
                if !seen[to] {
                    seen[to] = true;
                    path.push((to, 0));
                }
            } else {
                self.order.push(n);
                path.pop();
            }
        }
        self.order.reverse();
        self.at = vec![NONE; count];
        for (i, &n) in self.order.iter().enumerate() {
            self.at[n] = i;
        }
        let mut before = vec![Vec::new(); count];
        for &n in &self.order {
            self.edges[n].iter().for_each(|&to| before[to].push(n));
        }
        self.over = vec![NONE; count];
        self.over[0] = 0;
        let mut again = true;
        while again {
            again = false;
            for &n in &self.order[1..] {
                let mut over = NONE;
                for &b in &before[n] {
                    if self.over[b] == NONE {
                        continue;
                    }
                    let (mut x, mut y) = (b, if over == NONE { b } else { over });
                    while x != y {
                        while self.at[x] > self.at[y] {
                            x = self.over[x];
                        }
                        while self.at[y] > self.at[x] {
                            y = self.over[y];
                        }
                    }
                    over = x;
                }
                again |= self.over[n] != over;
                self.over[n] = over;
            }
        }
        self.begins = vec![false; count];
        self.ways = vec![0; count];
        for &n in &self.order {
            for &to in &self.edges[n] {
                if self.at[to] <= self.at[n] {
                    debug_assert!(self.is_over(to, n), "a loop has more than one way in");
                    self.begins[to] = true;
                } else {
                    self.ways[to] += 1;
                }
            }
        }
    }

    fn is_over(&self, over: usize, mut n: usize) -> bool {
        while self.at[n] > self.at[over] {
            n = self.over[n];
        }
        n == over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where `flow` goes by the choices given, as the blocks it comes through.
    fn walk(flow: &Flow, choices: &[usize]) -> Vec<usize> {
        let (mut n, mut numbers, mut came) = (0, vec![0; flow.nodes.len()], Vec::new());
        let mut choices = choices.iter();
        loop {
            n = match flow.nodes[n] {
                Node::Block(b) => {
                    came.push(b);
                    let edges = &flow.edges[n];
                    let Some(&c) = choices.next().filter(|_| !edges.is_empty()) else {
                        return came;
                    };
                    edges[c % edges.len()]
                }
                Node::Set { chooser, number } => {
                    numbers[chooser] = number as usize;
                    flow.edges[n][0]
                }
                Node::Choose => flow.edges[n][numbers[n]],
            };
        }
    }

    #[test]
    fn it_goes_the_same_ways() {
        let mut seed = 1u32;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        for _ in 0..500 {
            let count = 2 + random(12);
            let edges: Vec<Vec<usize>> = (0..count)
                .map(|_| (0..random(4)).map(|_| 1 + random(count - 1)).collect())
                .collect();
            let plain = Flow {
                nodes: (0..count).map(Node::Block).collect(),
                edges: edges.clone(),
                ..Flow::default()
            };
            // (That every loop has one way in is asserted there.)
            let flow = Flow::new(edges);
            for _ in 0..10 {
                let choices: Vec<usize> = (0..30).map(|_| random(12)).collect();
                assert_eq!(walk(&flow, &choices), walk(&plain, &choices));
            }
        }
    }
}
