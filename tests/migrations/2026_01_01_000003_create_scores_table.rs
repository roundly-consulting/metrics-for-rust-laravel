use laravel::db::Transaction;

/// Groups with a nullable value column: a group whose values are all NULL sums to NULL.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("scores", |table| {
            table.id();
            table.string("grp");
            table.integer("points").nullable();
            table.timestamps();
        })
        .await
}
