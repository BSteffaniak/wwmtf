//! Application-owned schema migrations built exclusively with `switchy` builders.

use switchy_database::{
    Database, DatabaseValue,
    schema::{Column, DataType, alter_table, create_index, create_table, drop_index, drop_table},
};
use switchy_schema::{
    discovery::code::{CodeMigration, CodeMigrationSource},
    runner::MigrationRunner,
};

/// Returns the versioned application schema migration source.
#[allow(clippy::too_many_lines)]
#[must_use]
pub fn app_migrations() -> CodeMigrationSource<'static> {
    let mut source = CodeMigrationSource::new();
    source.add_migration(table_migration(
        "001_users",
        "users",
        vec![
            text("user_id"),
            text("username_normalized"),
            text("username_display"),
            bigint("created_at_ms"),
        ],
        "user_id",
    ));
    source.add_migration(index_migration(
        "002_users_username_unique",
        "idx_users_username_normalized",
        "users",
        vec!["username_normalized"],
        true,
    ));
    source.add_migration(table_migration(
        "003_password_credentials",
        "password_credentials",
        vec![
            text("user_id"),
            text("password_hash"),
            bigint("updated_at_ms"),
        ],
        "user_id",
    ));
    source.add_migration(table_migration(
        "004_auth_sessions",
        "auth_sessions",
        vec![
            text("session_hash"),
            text("user_id"),
            bigint("expires_at_ms"),
            nullable_bigint("revoked_at_ms"),
            bigint("created_at_ms"),
        ],
        "session_hash",
    ));
    source.add_migration(table_migration(
        "005_games",
        "games",
        vec![
            text("game_id"),
            text("rules_id"),
            bigint("rules_version"),
            text("dictionary_id"),
            bigint("dictionary_version"),
            text("dictionary_checksum"),
            bigint("canonical_revision"),
            text("status"),
            bigint("created_at_ms"),
            bigint("updated_at_ms"),
        ],
        "game_id",
    ));
    source.add_migration(table_migration(
        "006_game_players",
        "game_players",
        vec![
            text("game_player_id"),
            text("game_id"),
            text("user_id"),
            bigint("seat"),
        ],
        "game_player_id",
    ));
    source.add_migration(index_migration(
        "007_game_players_unique",
        "idx_game_players_game_user",
        "game_players",
        vec!["game_id", "user_id"],
        true,
    ));
    source.add_migration(table_migration(
        "008_challenges",
        "challenges",
        vec![
            text("challenge_id"),
            text("challenger_user_id"),
            text("challenged_user_id"),
            text("status"),
            bigint("created_at_ms"),
            bigint("updated_at_ms"),
        ],
        "challenge_id",
    ));
    source.add_migration(table_migration(
        "009_invitations",
        "invitations",
        vec![
            text("invitation_id"),
            text("creator_user_id"),
            text("token_hash"),
            text("status"),
            bigint("expires_at_ms"),
            nullable_text("redeemed_by_user_id"),
            bigint("created_at_ms"),
        ],
        "invitation_id",
    ));
    source.add_migration(index_migration(
        "010_invitations_token_unique",
        "idx_invitations_token_hash",
        "invitations",
        vec!["token_hash"],
        true,
    ));
    source.add_migration(table_migration(
        "011_projection_checkpoints",
        "projection_checkpoints",
        vec![
            text("projection_id"),
            text("game_id"),
            bigint("revision"),
            bigint("updated_at_ms"),
        ],
        "projection_id",
    ));
    source.add_migration(table_migration(
        "012_game_summaries",
        "game_summaries",
        vec![
            text("game_id"),
            text("status"),
            nullable_text("active_player_user_id"),
            bigint("canonical_revision"),
            nullable_bigint("last_score"),
            nullable_text("winner_user_id"),
            bigint("updated_at_ms"),
        ],
        "game_id",
    ));
    source.add_migration(table_migration(
        "013_move_history",
        "move_history",
        vec![
            text("move_id"),
            text("game_id"),
            bigint("revision"),
            nullable_text("player_user_id"),
            text("event_kind"),
            bigint("score_delta"),
            bigint("created_at_ms"),
        ],
        "move_id",
    ));
    source.add_migration(index_migration(
        "014_move_history_revision_unique",
        "idx_move_history_game_revision",
        "move_history",
        vec!["game_id", "revision"],
        true,
    ));
    source.add_migration(table_migration(
        "015_user_score_totals",
        "user_score_totals",
        vec![
            text("user_id"),
            bigint("completed_games"),
            bigint("wins"),
            bigint("ties"),
            bigint("total_score"),
            bigint("updated_at_ms"),
        ],
        "user_id",
    ));
    source.add_migration(table_migration(
        "020_game_journal",
        "game_journal",
        vec![
            text("event_id"),
            text("game_id"),
            bigint("revision"),
            text("command_id"),
            text("idempotency_key"),
            bigint("payload_version"),
            text("payload"),
        ],
        "event_id",
    ));
    source.add_migration(index_migration(
        "021_game_journal_revision_unique",
        "idx_game_journal_game_revision",
        "game_journal",
        vec!["game_id", "revision"],
        true,
    ));
    source.add_migration(index_migration(
        "022_game_journal_command_unique",
        "idx_game_journal_game_command",
        "game_journal",
        vec!["game_id", "command_id"],
        true,
    ));
    source.add_migration(index_migration(
        "023_game_journal_idempotency_unique",
        "idx_game_journal_game_idempotency",
        "game_journal",
        vec!["game_id", "idempotency_key"],
        true,
    ));
    source.add_migration(table_migration(
        "024_game_snapshots",
        "game_snapshots",
        vec![
            text("snapshot_id"),
            text("game_id"),
            bigint("revision"),
            bigint("payload_version"),
            text("payload"),
            bigint("created_at_ms"),
        ],
        "snapshot_id",
    ));
    source.add_migration(CodeMigration::new(
        "025_drop_journal_command_unique".to_string(),
        Box::new(drop_index("idx_game_journal_game_command", "game_journal")),
        Some(Box::new(
            create_index("idx_game_journal_game_command")
                .table("game_journal")
                .columns(vec!["game_id", "command_id"])
                .unique(true),
        )),
    ));
    source.add_migration(CodeMigration::new(
        "026_drop_journal_idempotency_unique".to_string(),
        Box::new(drop_index(
            "idx_game_journal_game_idempotency",
            "game_journal",
        )),
        Some(Box::new(
            create_index("idx_game_journal_game_idempotency")
                .table("game_journal")
                .columns(vec!["game_id", "idempotency_key"])
                .unique(true),
        )),
    ));
    source.add_migration(table_migration(
        "027_game_commands",
        "game_commands",
        vec![
            text("game_command_id"),
            text("game_id"),
            text("command_id"),
            text("idempotency_key"),
            bigint("expected_revision"),
            bigint("resulting_revision"),
        ],
        "game_command_id",
    ));
    source.add_migration(index_migration(
        "028_game_commands_command_unique",
        "idx_game_commands_game_command",
        "game_commands",
        vec!["game_id", "command_id"],
        true,
    ));
    source.add_migration(index_migration(
        "029_game_commands_idempotency_unique",
        "idx_game_commands_game_idempotency",
        "game_commands",
        vec!["game_id", "idempotency_key"],
        true,
    ));
    source.add_migration(table_migration(
        "030_game_scores",
        "game_scores",
        vec![
            text("game_player_score_id"),
            text("game_id"),
            text("user_id"),
            bigint("score"),
            text("outcome"),
            bigint("updated_at_ms"),
        ],
        "game_player_score_id",
    ));
    source.add_migration(index_migration(
        "031_game_scores_user",
        "idx_game_scores_user",
        "game_scores",
        vec!["user_id"],
        false,
    ));
    source.add_migration(table_migration(
        "032_rack_preferences",
        "rack_preferences",
        vec![
            text("rack_preference_id"),
            text("game_id"),
            text("user_id"),
            text("tile_order"),
            bigint("updated_at_ms"),
        ],
        "rack_preference_id",
    ));
    source.add_migration(index_migration(
        "033_rack_preferences_game_user_unique",
        "idx_rack_preferences_game_user",
        "rack_preferences",
        vec!["game_id", "user_id"],
        true,
    ));
    source.add_migration(table_migration(
        "034_definition_cache",
        "definition_cache",
        vec![
            text("definition_cache_id"),
            text("provider"),
            bigint("provider_version"),
            text("language"),
            text("word"),
            text("status"),
            nullable_text("payload"),
            bigint("fetched_at_ms"),
            bigint("expires_at_ms"),
        ],
        "definition_cache_id",
    ));
    source.add_migration(table_migration(
        "035_external_identities",
        "external_identities",
        vec![
            text("external_identity_id"),
            text("provider"),
            text("issuer"),
            text("subject"),
            text("user_id"),
            nullable_text("provider_display_name"),
            nullable_text("provider_picture_url"),
            bigint("created_at_ms"),
            bigint("last_authenticated_at_ms"),
        ],
        "external_identity_id",
    ));
    source.add_migration(index_migration(
        "036_external_identities_issuer_subject_unique",
        "idx_external_identities_issuer_subject",
        "external_identities",
        vec!["issuer", "subject"],
        true,
    ));
    source.add_migration(index_migration(
        "037_external_identities_user_issuer_unique",
        "idx_external_identities_user_issuer",
        "external_identities",
        vec!["user_id", "issuer"],
        true,
    ));
    source.add_migration(table_migration(
        "038_auth_login_attempts",
        "auth_login_attempts",
        vec![
            text("attempt_id"),
            text("state_hash"),
            text("browser_binding_hash"),
            text("nonce"),
            text("pkce_verifier"),
            text("purpose"),
            nullable_text("existing_user_id"),
            nullable_text("continuation_invitation_id"),
            text("status"),
            bigint("created_at_ms"),
            bigint("expires_at_ms"),
            nullable_bigint("claimed_at_ms"),
            nullable_bigint("consumed_at_ms"),
        ],
        "attempt_id",
    ));
    source.add_migration(index_migration(
        "039_auth_login_attempts_state_unique",
        "idx_auth_login_attempts_state_hash",
        "auth_login_attempts",
        vec!["state_hash"],
        true,
    ));
    source.add_migration(table_migration(
        "040_user_profiles",
        "user_profiles",
        vec![
            text("user_id"),
            text("display_name"),
            text("display_name_source"),
            text("avatar_source"),
            nullable_text("provider_picture_url"),
            nullable_bigint("provider_picture_checked_at_ms"),
            bigint("updated_at_ms"),
        ],
        "user_id",
    ));
    source.add_migration(table_migration(
        "041_user_profile_images",
        "user_profile_images",
        vec![
            text("user_id"),
            text("content_type"),
            text("content_base64"),
            text("content_sha256"),
            bigint("width"),
            bigint("height"),
            bigint("updated_at_ms"),
        ],
        "user_id",
    ));
    source.add_migration(table_migration(
        "042_move_plans",
        "move_plans",
        vec![
            text("move_plan_id"),
            text("game_id"),
            text("user_id"),
            text("payload"),
            bigint("board_revision"),
            bigint("updated_at_ms"),
        ],
        "move_plan_id",
    ));
    source.add_migration(index_migration(
        "043_move_plans_game_user_unique",
        "idx_move_plans_game_user",
        "move_plans",
        vec!["game_id", "user_id"],
        true,
    ));
    source.add_migration(table_migration(
        "044_game_lobbies",
        "game_lobbies",
        vec![
            text("lobby_id"),
            text("creator_user_id"),
            text("status"),
            bigint("revision"),
            bigint("max_players"),
            bigint("board_size"),
            bigint("tile_set_count"),
            text("first_player_policy"),
            nullable_text("chosen_first_user_id"),
            text("invitation_token_hash"),
            bigint("invitation_expires_at_ms"),
            nullable_text("started_game_id"),
            bigint("created_at_ms"),
            bigint("updated_at_ms"),
        ],
        "lobby_id",
    ));
    source.add_migration(index_migration(
        "045_game_lobbies_token_unique",
        "idx_game_lobbies_invitation_token_hash",
        "game_lobbies",
        vec!["invitation_token_hash"],
        true,
    ));
    source.add_migration(table_migration(
        "046_game_lobby_members",
        "game_lobby_members",
        vec![
            text("lobby_member_id"),
            text("lobby_id"),
            text("user_id"),
            bigint("seat"),
            bigint("joined_at_ms"),
        ],
        "lobby_member_id",
    ));
    source.add_migration(index_migration(
        "047_game_lobby_members_user_unique",
        "idx_game_lobby_members_lobby_user",
        "game_lobby_members",
        vec!["lobby_id", "user_id"],
        true,
    ));
    source.add_migration(index_migration(
        "048_game_lobby_members_seat_unique",
        "idx_game_lobby_members_lobby_seat",
        "game_lobby_members",
        vec!["lobby_id", "seat"],
        true,
    ));
    source.add_migration(table_migration(
        "049_game_participant_summaries",
        "game_participant_summaries",
        vec![
            text("game_participant_summary_id"),
            text("game_id"),
            text("user_id"),
            bigint("seat"),
            bigint("score"),
            bigint("active"),
            nullable_text("outcome"),
            bigint("updated_at_ms"),
        ],
        "game_participant_summary_id",
    ));
    source.add_migration(index_migration(
        "050_game_participant_summaries_game_seat_unique",
        "idx_game_participant_summaries_game_seat",
        "game_participant_summaries",
        vec!["game_id", "seat"],
        true,
    ));
    source.add_migration(index_migration(
        "049_game_players_seat_unique",
        "idx_game_players_game_seat",
        "game_players",
        vec!["game_id", "seat"],
        true,
    ));
    source.add_migration(add_bigint_column_migration(
        "051_game_lobbies_remaining_tile_count",
        "game_lobbies",
        "show_remaining_tile_count",
        0,
    ));
    source.add_migration(add_bigint_column_migration(
        "052_game_lobbies_remaining_tile_faces",
        "game_lobbies",
        "show_remaining_tile_faces",
        0,
    ));
    source.add_migration(add_bigint_column_migration(
        "053_games_remaining_tile_count",
        "games",
        "show_remaining_tile_count",
        0,
    ));
    source.add_migration(add_bigint_column_migration(
        "054_games_remaining_tile_faces",
        "games",
        "show_remaining_tile_faces",
        0,
    ));
    source.add_migration(table_migration(
        "055_lobby_invitations",
        "lobby_invitations",
        vec![
            text("invitation_id"),
            text("lobby_id"),
            text("user_id"),
            text("status"),
            bigint("created_at_ms"),
        ],
        "invitation_id",
    ));
    // Attempts the mobile app started, which finish in the app: see
    // `mark_oidc_attempt_for_app`.
    source.add_migration(add_bigint_column_migration(
        "056_auth_login_attempts_returns_to_app",
        "auth_login_attempts",
        "returns_to_app",
        0,
    ));
    // The phones players' notifications go to: see `push`.
    source.add_migration(table_migration(
        "057_push_registrations",
        "push_registrations",
        vec![
            text("registration_key"),
            text("provider"),
            text("token"),
            text("user_id"),
            bigint("updated_at_ms"),
        ],
        "registration_key",
    ));
    source.add_migration(index_migration(
        "058_push_registrations_user",
        "idx_push_registrations_user_id",
        "push_registrations",
        vec!["user_id"],
        false,
    ));
    source
}

/// Runs all application-owned code migrations before traffic is accepted.
///
/// `HyperChad` shared-state migrations remain owned and executed by `HyperChad`; this runner uses a
/// separate metadata table for application schema versions.
///
/// # Errors
///
/// * Returns a schema migration error when migration discovery or execution fails.
pub async fn migrate_app(db: &dyn Database) -> switchy_schema::Result<()> {
    MigrationRunner::new(Box::new(app_migrations()))
        .with_table_name("__wwmtf_migrations")
        .run(db)
        .await
}

fn table_migration(
    id: &str,
    table: &'static str,
    columns: Vec<Column>,
    primary_key: &'static str,
) -> CodeMigration<'static> {
    let mut statement = create_table(table);
    for column in columns {
        statement = statement.column(column);
    }
    CodeMigration::new(
        id.to_string(),
        Box::new(statement.primary_key(primary_key)),
        Some(Box::new(drop_table(table).if_exists(true))),
    )
}

fn add_bigint_column_migration(
    id: &str,
    table: &'static str,
    name: &'static str,
    default: i64,
) -> CodeMigration<'static> {
    CodeMigration::new(
        id.to_string(),
        Box::new(alter_table(table).add_column(
            name.to_string(),
            DataType::BigInt,
            false,
            Some(DatabaseValue::Int64(default)),
        )),
        Some(Box::new(alter_table(table).drop_column(name.to_string()))),
    )
}

fn index_migration(
    id: &str,
    index: &'static str,
    table: &'static str,
    columns: Vec<&'static str>,
    unique: bool,
) -> CodeMigration<'static> {
    let statement = create_index(index)
        .table(table)
        .columns(columns)
        .unique(unique);
    CodeMigration::new(
        id.to_string(),
        Box::new(statement),
        Some(Box::new(drop_index(index, table).if_exists())),
    )
}

fn text(name: &str) -> Column {
    column(name, DataType::Text, false)
}

fn nullable_text(name: &str) -> Column {
    column(name, DataType::Text, true)
}

fn bigint(name: &str) -> Column {
    column(name, DataType::BigInt, false)
}

fn nullable_bigint(name: &str) -> Column {
    column(name, DataType::BigInt, true)
}

fn column(name: &str, data_type: DataType, nullable: bool) -> Column {
    Column {
        name: name.to_string(),
        nullable,
        auto_increment: false,
        data_type,
        default: None,
    }
}

#[cfg(test)]
mod tests {
    use futures_lite::future::block_on;
    use switchy_schema::{
        migration::MigrationSource as _,
        runner::{ExecutionStrategy, MigrationRunner},
    };

    use super::*;

    #[test]
    fn application_schema_has_stable_migration_count() {
        let source = app_migrations();
        let migrations = block_on(source.migrations()).expect("migrations are discoverable");
        assert_eq!(migrations.len(), 55);
        assert_eq!(migrations[0].id(), "001_users");
        assert_eq!(migrations[51].id(), "055_lobby_invitations");
        assert_eq!(
            migrations[52].id(),
            "056_auth_login_attempts_returns_to_app"
        );
        assert_eq!(migrations[53].id(), "057_push_registrations");
        assert_eq!(migrations[54].id(), "058_push_registrations_user");
    }

    #[test]
    fn every_retained_migration_version_upgrades_to_the_current_schema() {
        block_on(async {
            let migrations = app_migrations()
                .migrations()
                .await
                .expect("migrations are discoverable");
            for retained in migrations.iter().take(migrations.len() - 1) {
                let db = switchy_database_connection::builder()
                    .turso()
                    .with_in_memory()
                    .build()
                    .await
                    .expect("in-memory Turso opens");
                MigrationRunner::new(Box::new(app_migrations()))
                    .with_table_name("__wwmtf_migrations")
                    .with_strategy(ExecutionStrategy::UpTo(retained.id().to_string()))
                    .run(&*db)
                    .await
                    .expect("retained schema version installs");
                migrate_app(&*db)
                    .await
                    .expect("retained schema upgrades to current");

                for table in [
                    "users",
                    "password_credentials",
                    "auth_sessions",
                    "games",
                    "game_players",
                    "challenges",
                    "invitations",
                    "projection_checkpoints",
                    "game_summaries",
                    "move_history",
                    "user_score_totals",
                    "game_journal",
                    "game_commands",
                    "game_snapshots",
                    "game_scores",
                    "game_participant_summaries",
                    "rack_preferences",
                    "definition_cache",
                    "external_identities",
                    "auth_login_attempts",
                    "user_profiles",
                    "user_profile_images",
                    "move_plans",
                    "game_lobbies",
                    "game_lobby_members",
                ] {
                    assert!(
                        db.table_exists(table).await.expect("schema query succeeds"),
                        "{table} must exist after upgrading from {}",
                        retained.id()
                    );
                }
            }
        });
    }

    #[test]
    fn migrations_execute_on_the_turso_backend() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("in-memory Turso opens");
            migrate_app(&*db).await.expect("migrations run");

            for table in [
                "users",
                "auth_sessions",
                "games",
                "game_journal",
                "game_commands",
                "game_snapshots",
                "projection_checkpoints",
                "game_scores",
                "game_participant_summaries",
                "rack_preferences",
                "definition_cache",
                "external_identities",
                "auth_login_attempts",
                "user_profiles",
                "user_profile_images",
                "move_plans",
                "game_lobbies",
                "game_lobby_members",
            ] {
                assert!(db.table_exists(table).await.expect("schema query succeeds"));
            }
        });
    }
}
