// SQLite persistence for Fusion. One connection, owned by a dedicated actor
// thread (`actor::StoreHandle`), exposing the async `fusion_core::Repo` seam.
// Schema + versioned migrations in `schema`, plain SQL in `repo`.

pub mod actor;
pub mod repo;
pub mod schema;

pub use actor::StoreHandle;
