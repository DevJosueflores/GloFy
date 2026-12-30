//! glofy_std — biblioteca padrão nativa da linguagem GloFy, criada
//! do zero, sem dependência nenhuma. Linguagem geral de longa
//! escala: dados, coleções, matemática, acesso, eventos, arquivos,
//! rede, tarefas e segurança de recursos como conceito geral
//! (Store/Parcel/Receipt — estoque, vagas, cota, saldo como dado).
//! Nada de criptomoeda.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Exact decimal amount (scaled integer in this native version).
pub type Decimal = i64;

static NEXT_RESOURCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq)]
pub struct Resource {
    pub id: u64,
    pub name: String,
    pub total: Decimal,
    pub unique: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parcel {
    pub resource_id: u64,
    pub amount: Decimal,
    pub item_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Store {
    pub resource_id: Option<u64>,
    pub amount: Decimal,
    pub item_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub resource_id: u64,
    pub amount: Decimal,
    pub item_ids: Vec<u64>,
}

impl Resource {
    /// Create a named quantity (stock, seats, quota, account balance
    /// as plain data) and return it as an owned parcel.
    pub fn create(name: &str, amount: Decimal) -> Parcel {
        assert!(amount >= 0, "amount must not be negative");
        let resource = Resource {
            id: NEXT_RESOURCE.fetch_add(1, Ordering::SeqCst),
            name: name.to_string(),
            total: amount,
            unique: false,
        };
        Parcel { resource_id: resource.id, amount, item_ids: Vec::new() }
    }

    pub fn unique_items(name: &str, count: Decimal) -> Parcel {
        let _ = name;
        assert!(count > 0, "count must be positive");
        Parcel {
            resource_id: NEXT_RESOURCE.fetch_add(1, Ordering::SeqCst),
            amount: count,
            item_ids: (1..=count as u64).collect(),
        }
    }

    pub fn unique_item(name: &str, id: Decimal) -> Parcel {
        let _ = name;
        Parcel {
            resource_id: NEXT_RESOURCE.fetch_add(1, Ordering::SeqCst),
            amount: 1,
            item_ids: vec![id as u64],
        }
    }
}

impl Store {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_parcel(parcel: Parcel) -> Self {
        Store {
            resource_id: Some(parcel.resource_id),
            amount: parcel.amount,
            item_ids: parcel.item_ids,
        }
    }

    pub fn amount(&self) -> Decimal {
        self.amount
    }

    pub fn put(&mut self, parcel: Parcel) {
        match self.resource_id {
            None => self.resource_id = Some(parcel.resource_id),
            Some(id) => assert_eq!(id, parcel.resource_id, "resource mismatch"),
        }
        self.amount += parcel.amount;
        self.item_ids.extend(parcel.item_ids);
    }

    pub fn take(&mut self, amount: Decimal) -> Parcel {
        assert!(amount > 0, "amount must be positive");
        assert!(amount <= self.amount, "insufficient store balance");
        self.amount -= amount;
        let n = (amount.max(0) as usize).min(self.item_ids.len());
        let ids: Vec<u64> = self.item_ids.drain(..n).collect();
        Parcel {
            resource_id: self.resource_id.expect("empty store"),
            amount,
            item_ids: ids,
        }
    }

    pub fn take_item(&mut self, item_id: u64) -> Parcel {
        let pos = self.item_ids.iter().position(|&x| x == item_id).expect("item not in store");
        self.item_ids.remove(pos);
        self.amount -= 1;
        Parcel { resource_id: self.resource_id.expect("empty store"), amount: 1, item_ids: vec![item_id] }
    }

    pub fn increase(&mut self, amount: Decimal) {
        assert!(amount > 0, "amount must be positive");
        assert!(self.resource_id.is_some(), "cannot increase empty store");
        self.amount += amount;
    }

    pub fn decrease(&mut self, amount: Decimal) {
        assert!(amount > 0, "amount must be positive");
        assert!(amount <= self.amount, "insufficient store balance");
        self.amount -= amount;
    }

    pub fn receipt(&self) -> Receipt {
        Receipt {
            resource_id: self.resource_id.expect("empty store"),
            amount: self.amount,
            item_ids: self.item_ids.clone(),
        }
    }
}

impl Parcel {
    pub fn amount(&self) -> Decimal {
        self.amount
    }
}

impl Receipt {
    pub fn amount(&self) -> Decimal {
        self.amount
    }
}

/// Global component handle (own model).
pub type Global<T> = Box<T>;

pub fn globalize<T>(component: T) -> Global<T> {
    Box::new(component)
}

pub fn caller() -> String {
    std::env::var("GLOFY_CALLER").unwrap_or_else(|_| "alice".to_string())
}

/// Emit an event (recorded by the runtime; printed in this version).
pub fn emit<E: std::fmt::Debug>(event: E) {
    println!("event {:?}", event);
}

pub fn range(stop: Decimal) -> Vec<Decimal> {
    (0..stop).collect()
}

pub mod access {
    /// Declarative access check used by generated code.
    pub fn only(caller: &str, allowed: &str) {
        assert_eq!(caller, allowed, "access denied");
    }
}

pub mod math {
    use super::Decimal;

    pub fn percent_of(amount: Decimal, percent: Decimal) -> Decimal {
        assert!((0..=100).contains(&percent), "percent out of range");
        amount * percent / 100
    }
}

/// Data table: rows of named values.
#[derive(Debug, Clone, Default)]
pub struct Table {
    pub rows: Vec<HashMap<String, String>>,
}

impl Table {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(&mut self, row: HashMap<String, String>) {
        self.rows.push(row);
    }
    pub fn count(&self) -> Decimal {
        self.rows.len() as Decimal
    }
}

/// Files: named text contents (own model; host runtime maps to disk).
#[derive(Debug, Clone, Default)]
pub struct Files {
    pub data: HashMap<String, String>,
}

impl Files {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn write(&mut self, path: &str, content: &str) {
        self.data.insert(path.to_string(), content.to_string());
    }
    pub fn read(&self, path: &str) -> &str {
        self.data.get(path).map(|s| s.as_str()).expect("file not found")
    }
    pub fn exists(&self, path: &str) -> bool {
        self.data.contains_key(path)
    }
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = self.data.keys().cloned().collect();
        names.sort();
        names
    }
}

/// Network service: routes and responses.
#[derive(Debug, Clone, Default)]
pub struct Network {
    pub routes: HashMap<String, String>,
    pub requests: Vec<String>,
}

impl Network {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn route(&mut self, path: &str, response: &str) {
        self.routes.insert(path.to_string(), response.to_string());
    }
    pub fn get(&mut self, path: &str) -> &str {
        self.requests.push(path.to_string());
        self.routes.get(path).map(|s| s.as_str()).expect("route not found")
    }
    pub fn count(&self) -> Decimal {
        self.requests.len() as Decimal
    }
}

/// Task queue for automation, executed in order.
#[derive(Debug, Clone, Default)]
pub struct Tasks {
    pub queue: Vec<String>,
    pub done: Vec<String>,
}

impl Tasks {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, name: &str) {
        self.queue.push(name.to_string());
    }
    pub fn run_next(&mut self) -> String {
        assert!(!self.queue.is_empty(), "no pending task");
        let task = self.queue.remove(0);
        self.done.push(task.clone());
        task
    }
    pub fn pending(&self) -> Decimal {
        self.queue.len() as Decimal
    }
}

/// Event log.
#[derive(Debug, Clone, Default)]
pub struct EventLog {
    pub entries: Vec<String>,
}

impl EventLog {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn record(&mut self, name: &str) {
        self.entries.push(name.to_string());
    }
    pub fn count(&self) -> Decimal {
        self.entries.len() as Decimal
    }
    pub fn last(&self) -> &str {
        self.entries.last().map(|s| s.as_str()).unwrap_or("")
    }
}

pub mod prelude {
    pub use super::{
        access, caller, emit, globalize, math, range, Decimal, EventLog, Files,
        Global, Network, Parcel, Receipt, Resource, Store, Table, Tasks,
    };
    pub use std::collections::HashMap;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_parcel_receipt_flow() {
        let mut store = Store::from_parcel(Resource::create("saldo", 1000));
        let parcel = store.take(250);
        assert_eq!(parcel.amount(), 250);
        assert_eq!(store.amount(), 750);
        store.put(parcel);
        assert_eq!(store.receipt().amount(), 1000);
        store.increase(500);
        store.decrease(200);
        assert_eq!(store.amount(), 1300);
    }

    #[test]
    fn unique_items_inventory() {
        let mut store = Store::from_parcel(Resource::unique_items("equipamento", 40));
        let item = store.take_item(7);
        assert_eq!(item.item_ids, vec![7]);
        assert_eq!(store.amount(), 39);
    }

    #[test]
    fn data_files_network_tasks_events() {
        let mut table = Table::new();
        let mut row = HashMap::new();
        row.insert("name".to_string(), "alice".to_string());
        table.insert(row);
        assert_eq!(table.count(), 1);

        let mut files = Files::new();
        files.write("notas.txt", "GloFy");
        assert_eq!(files.read("notas.txt"), "GloFy");
        assert!(files.exists("notas.txt"));

        let mut network = Network::new();
        network.route("/", "ok");
        assert_eq!(network.get("/"), "ok");
        assert_eq!(network.count(), 1);

        let mut tasks = Tasks::new();
        tasks.add("backup");
        tasks.add("relatorio");
        assert_eq!(tasks.run_next(), "backup");
        assert_eq!(tasks.pending(), 1);

        let mut log = EventLog::new();
        log.record("inicio");
        assert_eq!(log.last(), "inicio");
        assert_eq!(math::percent_of(200, 25), 50);
    }
}
