use laravel::db::AnyTransaction;

/// A table whose date columns need quoting, and one with a nullable boolean to group by.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("occurrences", |table| {
            table.id();
            table.timestamp("order").nullable();
            table.timestamp("occurredAt").nullable();
        })
        .await?;
    tx.schema()
        .create("flags", |table| {
            table.id();
            table.boolean("active").nullable();
            table.timestamps();
        })
        .await
}
