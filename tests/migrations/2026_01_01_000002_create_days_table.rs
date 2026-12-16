use laravel::db::Transaction;

/// A table with a `date` column to partition on: PostgreSQL and MySQL return it as a DATE, not
/// as text.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("days", |table| {
            table.id();
            table.date("day");
            table.timestamps();
        })
        .await
}
