//! Decoding a document piece by piece.
//!
//! A tree of [`Value`]s takes several times the memory of the document it
//! describes. So the lists that a large document consists of are walked here,
//! and only one item at a time becomes a tree. Anything unexpected ends the
//! attempt: the caller then reads the text as a whole, and reports what is
//! wrong with it.
use super::{attr, block, inline, list_attributes};
use folio_core::model::{Block, Inline};
use serde_json::{Map, Value};

/// Containers nested deeper than this are decoded as one item.
const MAX_CONTAINER_DEPTH: usize = 32;

/// The members of the document object without its blocks, and the blocks.
pub(super) fn document(bytes: &[u8]) -> Option<(Map<String, Value>, Vec<Block>)> {
    let mut input = Input { bytes, position: 0 };
    let mut members = Map::new();
    let mut blocks = None;
    input.token(b"{").then_some(())?;
    loop {
        let Value::String(key) = input.value()? else {
            return None;
        };
        input.token(b":").then_some(())?;
        if key == "blocks" {
            blocks = Some(input.blocks(0)?);
        } else {
            members.insert(key, input.value()?);
        }
        if !input.token(b",") {
            break;
        }
    }
    input.token(b"}").then_some(())?;
    input.skip_blanks();
    (input.position == bytes.len()).then_some(())?;
    Some((members, blocks?))
}

struct Input<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl Input<'_> {
    fn skip_blanks(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.bytes.get(self.position) {
            self.position += 1;
        }
    }

    /// Step over `token` and the blanks before it, if it comes next.
    fn token(&mut self, token: &[u8]) -> bool {
        self.skip_blanks();
        let is_next = self.bytes[self.position..].starts_with(token);
        if is_next {
            self.position += token.len();
        }
        is_next
    }

    fn value(&mut self) -> Option<Value> {
        let rest = &self.bytes[self.position..];
        let mut values = serde_json::Deserializer::from_slice(rest).into_iter::<Value>();
        let value = values.next()?.ok()?;
        self.position += values.byte_offset();
        Some(value)
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut items = Vec::new();
        self.token(b"[").then_some(())?;
        if self.token(b"]") {
            return Some(items);
        }
        loop {
            items.push(item(self)?);
            if !self.token(b",") {
                break;
            }
        }
        self.token(b"]").then_some(items)
    }

    fn inlines(&mut self) -> Option<Vec<Inline>> {
        self.list(|input| inline(&input.value()?, "").ok())
    }

    fn blocks(&mut self, depth: usize) -> Option<Vec<Block>> {
        self.list(|input| input.block(depth))
    }

    fn items(&mut self, depth: usize) -> Option<Vec<Vec<Block>>> {
        self.list(|input| input.blocks(depth))
    }

    fn block(&mut self, depth: usize) -> Option<Block> {
        let start = self.position;
        let Some(container) = self.container().filter(|_| depth < MAX_CONTAINER_DEPTH) else {
            self.position = start;
            return block(&self.value()?, "").ok();
        };
        let inner = depth + 1;
        let content = match container {
            Container::Plain => Block::Plain(self.inlines()?),
            Container::Para => Block::Para(self.inlines()?),
            Container::BlockQuote => Block::BlockQuote(self.blocks(inner)?),
            Container::BulletList => Block::BulletList(self.items(inner)?),
            Container::OrderedList => {
                self.token(b"[").then_some(())?;
                let attributes = list_attributes(&self.value()?, "").ok()?;
                self.token(b",").then_some(())?;
                let items = self.items(inner)?;
                self.token(b"]").then_some(())?;
                Block::OrderedList(attributes, items)
            }
            Container::Div => {
                self.token(b"[").then_some(())?;
                let attributes = attr(&self.value()?, "").ok()?;
                self.token(b",").then_some(())?;
                let blocks = self.blocks(inner)?;
                self.token(b"]").then_some(())?;
                Block::Div(attributes, blocks)
            }
        };
        self.token(b"}").then_some(content)
    }

    /// Step over the start of a block that holds a list of other nodes. A
    /// block written with its members in another order is not recognized.
    fn container(&mut self) -> Option<Container> {
        for token in [&b"{"[..], b"\"t\"", b":"] {
            self.token(token).then_some(())?;
        }
        let (_, container) = CONTAINERS
            .into_iter()
            .find(|(name, _)| self.token(name.as_bytes()))?;
        for token in [&b","[..], b"\"c\"", b":"] {
            self.token(token).then_some(())?;
        }
        Some(container)
    }
}

#[derive(Clone, Copy)]
enum Container {
    Plain,
    Para,
    BlockQuote,
    BulletList,
    OrderedList,
    Div,
}

const CONTAINERS: [(&str, Container); 6] = [
    ("\"Plain\"", Container::Plain),
    ("\"Para\"", Container::Para),
    ("\"BlockQuote\"", Container::BlockQuote),
    ("\"BulletList\"", Container::BulletList),
    ("\"OrderedList\"", Container::OrderedList),
    ("\"Div\"", Container::Div),
];
