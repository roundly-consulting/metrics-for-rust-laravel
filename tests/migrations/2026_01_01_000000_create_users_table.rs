use laravel::db::Transaction;

/// The host table the metrics read: the PHP twin's test `users` table.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.decimal("balance", 20, 10).default(0);
            table.string("type").default("user");
            table.string("plan").nullable();
            table.timestamps();
        })
        .await
}
