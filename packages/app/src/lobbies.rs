//! Durable private multiplayer lobby lifecycle and creation policy.

use std::fmt::Write as _;

use sha2::{Digest as _, Sha256};
use switchy_database::{
    Database,
    query::{FilterableQuery as _, SortDirection},
};
use thiserror::Error;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;
use wwmtf_game_domain::{GameId, generated_rule_profile};

/// Deployment-owned limits for accepting new game configurations.
///
/// These limits never participate in replay. A started game carries all canonical state needed to
/// recover even when a later deployment changes this policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameCreationPolicy {
    pub max_players: usize,
    pub max_board_size: u8,
    pub max_tile_sets: u8,
}

impl GameCreationPolicy {
    /// Creates validated resource policy.
    ///
    /// # Errors
    ///
    /// Returns [`LobbyError::InvalidPolicy`] when any limit cannot admit a valid game.
    pub const fn new(
        max_players: usize,
        max_board_size: u8,
        max_tile_sets: u8,
    ) -> Result<Self, LobbyError> {
        if max_players < 2 || max_board_size == 0 || max_tile_sets == 0 {
            return Err(LobbyError::InvalidPolicy);
        }
        Ok(Self {
            max_players,
            max_board_size,
            max_tile_sets,
        })
    }

    #[allow(clippy::suspicious_operation_groupings)]
    const fn validate(self, settings: &LobbySettings) -> Result<(), LobbyError> {
        if settings.max_players < 2
            || settings.max_players > self.max_players
            || settings.board_size == 0
            || settings.board_size > self.max_board_size
            || settings.tile_set_count == 0
            || settings.tile_set_count > self.max_tile_sets
        {
            return Err(LobbyError::InvalidSettings);
        }
        Ok(())
    }
}

/// Creator-selected first-turn behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstPlayerPolicy {
    Random,
    Creator,
    Chosen(String),
}

impl FirstPlayerPolicy {
    const fn as_str(&self) -> &'static str {
        match self {
            Self::Random => "RANDOM",
            Self::Creator => "CREATOR",
            Self::Chosen(_) => "CHOSEN",
        }
    }
}

/// Presentation policy fixed when a game starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameVisibilitySettings {
    pub show_remaining_tile_count: bool,
    pub show_remaining_tile_faces: bool,
}

impl Default for GameVisibilitySettings {
    fn default() -> Self {
        Self {
            show_remaining_tile_count: true,
            show_remaining_tile_faces: true,
        }
    }
}

/// Settings visible to every lobby member before start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbySettings {
    pub max_players: usize,
    pub board_size: u8,
    pub tile_set_count: u8,
    pub first_player: FirstPlayerPolicy,
    pub visibility: GameVisibilitySettings,
}

/// Raw secret returned once to the creator for link transport.
#[derive(Clone, PartialEq, Eq)]
pub struct LobbyInvitationToken(String);

impl std::fmt::Debug for LobbyInvitationToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LobbyInvitationToken([REDACTED])")
    }
}

impl LobbyInvitationToken {
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// Public lobby member in durable seat order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbyMember {
    pub user_id: String,
    pub seat: usize,
}

/// Authorized durable lobby view without its invitation secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameLobby {
    pub lobby_id: String,
    pub creator_user_id: String,
    pub status: String,
    pub revision: u64,
    pub settings: LobbySettings,
    pub members: Vec<LobbyMember>,
    pub usernames: std::collections::BTreeMap<String, String>,
    pub invited_usernames: Vec<String>,
    pub started_game_id: Option<GameId>,
}

/// Creates an open private lobby and creator membership atomically.
///
/// # Errors
///
/// Returns validation, timestamp, serialization, collision, or database failures.
pub async fn create_lobby(
    db: &dyn Database,
    creator_user_id: &str,
    settings: LobbySettings,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
    invitation_lifetime: Duration,
) -> Result<(String, LobbyInvitationToken), LobbyError> {
    let tx = db.begin_transaction().await?;
    let created = create_lobby_in_transaction(
        &*tx,
        creator_user_id,
        &settings,
        policy,
        now,
        invitation_lifetime,
    )
    .await?;
    tx.commit().await?;
    Ok(created)
}

async fn create_lobby_in_transaction(
    tx: &dyn Database,
    creator_user_id: &str,
    settings: &LobbySettings,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
    invitation_lifetime: Duration,
) -> Result<(String, LobbyInvitationToken), LobbyError> {
    policy.validate(settings)?;
    if let FirstPlayerPolicy::Chosen(user_id) = &settings.first_player
        && user_id != creator_user_id
    {
        return Err(LobbyError::InvalidSettings);
    }
    let expires = now
        .checked_add(invitation_lifetime)
        .ok_or(LobbyError::Timestamp)?;
    let now_ms = timestamp_ms(now)?;
    let expires_ms = timestamp_ms(expires)?;
    for _ in 0..4 {
        let lobby_id = Uuid::new_v4().to_string();
        let token = LobbyInvitationToken(format!("{}{}", Uuid::new_v4(), Uuid::new_v4()));
        let token_hash = token_hash(token.expose());
        if !tx
            .select("game_lobbies")
            .where_eq("invitation_token_hash", token_hash.clone())
            .execute(tx)
            .await?
            .is_empty()
        {
            continue;
        }
        tx.insert("game_lobbies")
            .value("lobby_id", lobby_id.clone())
            .value("creator_user_id", creator_user_id)
            .value("status", "OPEN")
            .value("revision", 1_i64)
            .value("max_players", usize_i64(settings.max_players)?)
            .value("board_size", i64::from(settings.board_size))
            .value("tile_set_count", i64::from(settings.tile_set_count))
            .value(
                "show_remaining_tile_count",
                i64::from(settings.visibility.show_remaining_tile_count),
            )
            .value(
                "show_remaining_tile_faces",
                i64::from(settings.visibility.show_remaining_tile_faces),
            )
            .value("first_player_policy", settings.first_player.as_str())
            .value(
                "chosen_first_user_id",
                match &settings.first_player {
                    FirstPlayerPolicy::Chosen(user) => Some(user.clone()),
                    _ => None,
                },
            )
            .value("invitation_token_hash", token_hash)
            .value("invitation_expires_at_ms", expires_ms)
            .value("started_game_id", Option::<String>::None)
            .value("created_at_ms", now_ms)
            .value("updated_at_ms", now_ms)
            .execute(tx)
            .await?;
        insert_member(tx, &lobby_id, creator_user_id, 0, now_ms).await?;
        return Ok((lobby_id, token));
    }
    Err(LobbyError::Collision)
}

/// Joins an open lobby through its secret token.
///
/// # Errors
///
/// Returns [`LobbyError::Unavailable`] for invalid, expired, duplicate, closed, or full lobbies.
pub async fn join_lobby(
    db: &dyn Database,
    token: &str,
    user_id: &str,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
) -> Result<String, LobbyError> {
    let tx = db.begin_transaction().await?;
    let rows = tx
        .select("game_lobbies")
        .where_eq("invitation_token_hash", token_hash(token))
        .where_eq("status", "OPEN")
        .execute(&*tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    let lobby_id = string(row, "lobby_id")?;
    let settings = settings(row)?;
    policy.validate(&settings)?;
    if signed(row, "invitation_expires_at_ms")? <= timestamp_ms(now)? {
        return Err(LobbyError::Unavailable);
    }
    let members = member_rows(&*tx, &lobby_id).await?;
    if members.len() >= settings.max_players
        || members.iter().any(|member| member.user_id == user_id)
    {
        return Err(LobbyError::Unavailable);
    }
    insert_member(&*tx, &lobby_id, user_id, members.len(), timestamp_ms(now)?).await?;
    let updated = tx
        .update("game_lobbies")
        .value(
            "revision",
            signed(row, "revision")?
                .checked_add(1)
                .ok_or(LobbyError::Invalid)?,
        )
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id.clone())
        .where_eq("status", "OPEN")
        .where_eq("revision", signed(row, "revision")?)
        .execute(&*tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    tx.commit().await?;
    Ok(lobby_id)
}

/// Joins an open lobby through its unguessable durable lobby identity.
///
/// # Errors
///
/// Returns [`LobbyError::Unavailable`] for unknown, expired, duplicate, closed, or full lobbies.
pub async fn join_lobby_by_id(
    db: &dyn Database,
    lobby_id: &str,
    user_id: &str,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
) -> Result<String, LobbyError> {
    let tx = db.begin_transaction().await?;
    join_lobby_in_transaction(&*tx, lobby_id, user_id, policy, now).await?;
    tx.commit().await?;
    Ok(lobby_id.to_string())
}

async fn join_lobby_in_transaction(
    tx: &dyn Database,
    lobby_id: &str,
    user_id: &str,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
) -> Result<(), LobbyError> {
    let rows = tx
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .execute(tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    let settings = settings(row)?;
    policy.validate(&settings)?;
    if signed(row, "invitation_expires_at_ms")? <= timestamp_ms(now)? {
        return Err(LobbyError::Unavailable);
    }
    let members = member_rows(tx, lobby_id).await?;
    if members.len() >= settings.max_players
        || members.iter().any(|member| member.user_id == user_id)
    {
        return Err(LobbyError::Unavailable);
    }
    insert_member(tx, lobby_id, user_id, members.len(), timestamp_ms(now)?).await?;
    let revision = signed(row, "revision")?;
    let updated = tx
        .update("game_lobbies")
        .value(
            "revision",
            revision.checked_add(1).ok_or(LobbyError::Invalid)?,
        )
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .where_eq("revision", revision)
        .execute(tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    Ok(())
}

/// Invites an exact username to an open lobby as its creator; answers the
/// invited user's id.
///
/// # Errors
///
/// Returns authorization, availability, username, or persistence errors.
pub async fn invite_lobby_username(
    db: &dyn Database,
    lobby_id: &str,
    creator_user_id: &str,
    username: &str,
    now: OffsetDateTime,
) -> Result<String, LobbyError> {
    let normalized = crate::normalize_username(username.trim().trim_start_matches('@'))
        .map_err(|_| LobbyError::UnknownUsername)?;
    let (user_id, _) = crate::find_user_by_username(db, &normalized)
        .await?
        .ok_or(LobbyError::UnknownUsername)?;
    let tx = db.begin_transaction().await?;
    invite_user_in_transaction(&*tx, lobby_id, creator_user_id, &user_id, now).await?;
    tx.commit().await?;
    Ok(user_id)
}

async fn invite_user_in_transaction(
    tx: &dyn Database,
    lobby_id: &str,
    creator_user_id: &str,
    user_id: &str,
    now: OffsetDateTime,
) -> Result<(), LobbyError> {
    let lobby = load_lobby(tx, lobby_id, creator_user_id).await?;
    if lobby.creator_user_id != creator_user_id {
        return Err(LobbyError::Unauthorized);
    }
    let rows = tx
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .execute(tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    if lobby.status != "OPEN"
        || signed(row, "invitation_expires_at_ms")? <= timestamp_ms(now)?
        || lobby.members.len() >= lobby.settings.max_players
        || lobby.members.iter().any(|member| member.user_id == user_id)
    {
        return Err(LobbyError::Unavailable);
    }
    let updated = tx
        .update("game_lobbies")
        .value(
            "revision",
            signed(row, "revision")?
                .checked_add(1)
                .ok_or(LobbyError::Invalid)?,
        )
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .where_eq("revision", signed(row, "revision")?)
        .execute(tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    let id = format!("{lobby_id}:{user_id}");
    let existing = tx
        .select("lobby_invitations")
        .where_eq("invitation_id", id.clone())
        .execute(tx)
        .await?;
    if !existing.is_empty() {
        return Err(LobbyError::AlreadyInvited);
    }
    tx.insert("lobby_invitations")
        .value("invitation_id", id)
        .value("lobby_id", lobby_id)
        .value("user_id", user_id)
        .value("status", "PENDING")
        .value("created_at_ms", timestamp_ms(now)?)
        .execute(tx)
        .await?;
    Ok(())
}

/// Accepts or declines a private lobby invitation as its recipient.
///
/// # Errors
///
/// Returns availability, policy, or persistence errors.
pub async fn respond_lobby_invitation(
    db: &dyn Database,
    lobby_id: &str,
    user_id: &str,
    accept: bool,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
) -> Result<(), LobbyError> {
    let tx = db.begin_transaction().await?;
    let updated = tx
        .update("lobby_invitations")
        .value("status", if accept { "ACCEPTED" } else { "DECLINED" })
        .where_eq("lobby_id", lobby_id)
        .where_eq("user_id", user_id)
        .where_eq("status", "PENDING")
        .execute(&*tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Unavailable);
    }
    if accept {
        join_lobby_in_transaction(&*tx, lobby_id, user_id, policy, now).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Loads a lobby for one current member.
///
/// # Errors
///
/// Returns unavailable or malformed persistence errors.
pub async fn load_lobby(
    db: &dyn Database,
    lobby_id: &str,
    user_id: &str,
) -> Result<GameLobby, LobbyError> {
    let members = member_rows(db, lobby_id).await?;
    if !members.iter().any(|member| member.user_id == user_id) {
        return Err(LobbyError::Unavailable);
    }
    let rows = db
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .execute(db)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    let mut usernames = std::collections::BTreeMap::new();
    for member in &members {
        usernames.insert(
            member.user_id.clone(),
            lobby_username(db, &member.user_id).await?,
        );
    }
    let mut invited_usernames = Vec::new();
    if string(row, "creator_user_id")? == user_id {
        for invite in db
            .select("lobby_invitations")
            .where_eq("lobby_id", lobby_id)
            .where_eq("status", "PENDING")
            .execute(db)
            .await?
        {
            invited_usernames.push(lobby_username(db, &string(&invite, "user_id")?).await?);
        }
        invited_usernames.sort();
    }
    Ok(GameLobby {
        usernames,
        invited_usernames,
        lobby_id: lobby_id.to_string(),
        creator_user_id: string(row, "creator_user_id")?,
        status: string(row, "status")?,
        revision: unsigned(row, "revision")?,
        settings: settings(row)?,
        members,
        started_game_id: optional_string(row, "started_game_id")?
            .map(|id| id.parse())
            .transpose()
            .map_err(|_| LobbyError::Invalid)?,
    })
}

/// Public summary shown on an invite link before the viewer joins.
///
/// Holds only what an invite holder may see: the host's display name, the lobby settings, and
/// the seat count. Other members and pending invitees stay private.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbyInvitePreview {
    pub host_username: String,
    pub settings: LobbySettings,
    pub joined: usize,
    pub already_joined: bool,
}

/// Loads the public invite summary of an open, unexpired lobby.
///
/// # Errors
///
/// Returns [`LobbyError::Unavailable`] for unknown, closed, or expired lobbies.
pub async fn preview_lobby_invite(
    db: &dyn Database,
    lobby_id: &str,
    user_id: &str,
    now: OffsetDateTime,
) -> Result<LobbyInvitePreview, LobbyError> {
    let rows = db
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .execute(db)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    if signed(row, "invitation_expires_at_ms")? <= timestamp_ms(now)? {
        return Err(LobbyError::Unavailable);
    }
    let members = member_rows(db, lobby_id).await?;
    Ok(LobbyInvitePreview {
        host_username: lobby_username(db, &string(row, "creator_user_id")?).await?,
        settings: settings(row)?,
        joined: members.len(),
        already_joined: members.iter().any(|member| member.user_id == user_id),
    })
}

/// Finds the newest open lobby that one of `inviter_user_ids` created and invited `user_id` to.
///
/// Used as a heuristic "rematch offered" hint on a completed game: lobbies carry no link back to
/// a source game, so this matches on the inviter only. Returns `(lobby_id, inviter_user_id)`.
///
/// # Errors
///
/// Returns malformed-row or database failures.
pub async fn pending_lobby_invite_from(
    db: &dyn Database,
    user_id: &str,
    inviter_user_ids: &std::collections::BTreeSet<String>,
) -> Result<Option<(String, String)>, LobbyError> {
    let mut newest: Option<(i64, String, String)> = None;
    for invite in db
        .select("lobby_invitations")
        .where_eq("user_id", user_id)
        .where_eq("status", "PENDING")
        .execute(db)
        .await?
    {
        let lobby_id = string(&invite, "lobby_id")?;
        let created = signed(&invite, "created_at_ms")?;
        let lobbies = db
            .select("game_lobbies")
            .where_eq("lobby_id", lobby_id.clone())
            .where_eq("status", "OPEN")
            .execute(db)
            .await?;
        let Some(lobby) = lobbies.first() else {
            continue;
        };
        let creator = string(lobby, "creator_user_id")?;
        if inviter_user_ids.contains(&creator)
            && newest.as_ref().is_none_or(|(at, _, _)| created > *at)
        {
            newest = Some((created, lobby_id, creator));
        }
    }
    Ok(newest.map(|(_, lobby_id, creator)| (lobby_id, creator)))
}

async fn lobby_username(db: &dyn Database, user_id: &str) -> Result<String, LobbyError> {
    let rows = db
        .select("users")
        .where_eq("user_id", user_id)
        .execute(db)
        .await?;
    string(rows.first().ok_or(LobbyError::Invalid)?, "username_display")
}

/// Updates settings for an open lobby as its creator.
///
/// # Errors
///
/// Returns authorization, policy, membership, conflict, or persistence failures.
pub async fn update_lobby_settings(
    db: &dyn Database,
    lobby_id: &str,
    creator_user_id: &str,
    settings: LobbySettings,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
) -> Result<(), LobbyError> {
    policy.validate(&settings)?;
    let tx = db.begin_transaction().await?;
    let rows = tx
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .execute(&*tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    if string(row, "creator_user_id")? != creator_user_id {
        return Err(LobbyError::Unauthorized);
    }
    if let FirstPlayerPolicy::Chosen(user_id) = &settings.first_player
        && !member_rows(&*tx, lobby_id)
            .await?
            .iter()
            .any(|member| &member.user_id == user_id)
    {
        return Err(LobbyError::NotReady);
    }
    let revision = signed(row, "revision")?;
    let updated = tx
        .update("game_lobbies")
        .value("max_players", usize_i64(settings.max_players)?)
        .value("board_size", i64::from(settings.board_size))
        .value("tile_set_count", i64::from(settings.tile_set_count))
        .value(
            "show_remaining_tile_count",
            i64::from(settings.visibility.show_remaining_tile_count),
        )
        .value(
            "show_remaining_tile_faces",
            i64::from(settings.visibility.show_remaining_tile_faces),
        )
        .value("first_player_policy", settings.first_player.as_str())
        .value(
            "chosen_first_user_id",
            match settings.first_player {
                FirstPlayerPolicy::Chosen(user_id) => Some(user_id),
                FirstPlayerPolicy::Random | FirstPlayerPolicy::Creator => None,
            },
        )
        .value(
            "revision",
            revision.checked_add(1).ok_or(LobbyError::Invalid)?,
        )
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .where_eq("revision", revision)
        .execute(&*tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    tx.commit().await?;
    Ok(())
}

/// Cancels an open lobby as its creator, revoking its join link.
///
/// # Errors
///
/// Returns authorization, conflict, or persistence failures.
pub async fn cancel_lobby(
    db: &dyn Database,
    lobby_id: &str,
    creator_user_id: &str,
    now: OffsetDateTime,
) -> Result<(), LobbyError> {
    let tx = db.begin_transaction().await?;
    let rows = tx
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .execute(&*tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    if string(row, "creator_user_id")? != creator_user_id {
        return Err(LobbyError::Unauthorized);
    }
    let revision = signed(row, "revision")?;
    let updated = tx
        .update("game_lobbies")
        .value("status", "CANCELLED")
        .value(
            "revision",
            revision.checked_add(1).ok_or(LobbyError::Invalid)?,
        )
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .where_eq("revision", revision)
        .execute(&*tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    tx.commit().await?;
    Ok(())
}

/// Removes a non-creator from an open lobby and compacts durable seat order.
///
/// # Errors
///
/// Returns authorization, conflict, or persistence failures.
pub async fn leave_lobby(
    db: &dyn Database,
    lobby_id: &str,
    user_id: &str,
    now: OffsetDateTime,
) -> Result<(), LobbyError> {
    let tx = db.begin_transaction().await?;
    let rows = tx
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .execute(&*tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    if string(row, "creator_user_id")? == user_id {
        return Err(LobbyError::Unauthorized);
    }
    let removed = tx
        .delete("game_lobby_members")
        .where_eq("lobby_id", lobby_id)
        .where_eq("user_id", user_id)
        .execute(&*tx)
        .await?;
    if removed.len() != 1 {
        return Err(LobbyError::Unavailable);
    }
    let members = member_rows(&*tx, lobby_id).await?;
    for (seat, member) in members.iter().enumerate() {
        tx.update("game_lobby_members")
            .value(
                "seat",
                -i64::try_from(seat).map_err(|_| LobbyError::Invalid)? - 1,
            )
            .where_eq("lobby_id", lobby_id)
            .where_eq("user_id", member.user_id.clone())
            .execute(&*tx)
            .await?;
    }
    for (seat, member) in members.iter().enumerate() {
        tx.update("game_lobby_members")
            .value("seat", usize_i64(seat)?)
            .where_eq("lobby_id", lobby_id)
            .where_eq("user_id", member.user_id.clone())
            .execute(&*tx)
            .await?;
    }
    let revision = signed(row, "revision")?;
    let updated = tx
        .update("game_lobbies")
        .value(
            "revision",
            revision.checked_add(1).ok_or(LobbyError::Invalid)?,
        )
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .where_eq("revision", revision)
        .execute(&*tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    tx.commit().await?;
    Ok(())
}

/// Starts an open lobby exactly once and returns the canonical game.
///
/// # Errors
///
/// Returns authorization, readiness, conflict, game-creation, or persistence failures.
pub async fn start_lobby(
    db: &dyn Database,
    lobby_id: &str,
    creator_user_id: &str,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
    shuffle_seed: u64,
) -> Result<GameId, LobbyError> {
    let tx = db.begin_transaction().await?;
    let rows = tx
        .select("game_lobbies")
        .where_eq("lobby_id", lobby_id)
        .execute(&*tx)
        .await?;
    let row = rows.first().ok_or(LobbyError::Unavailable)?;
    if string(row, "creator_user_id")? != creator_user_id {
        return Err(LobbyError::Unauthorized);
    }
    if string(row, "status")? == "STARTED" {
        return optional_string(row, "started_game_id")?
            .ok_or(LobbyError::Invalid)?
            .parse()
            .map_err(|_| LobbyError::Invalid);
    }
    if string(row, "status")? != "OPEN" {
        return Err(LobbyError::Unavailable);
    }
    let settings = settings(row)?;
    policy.validate(&settings)?;
    let members = member_rows(&*tx, lobby_id).await?;
    if members.len() < 2 {
        return Err(LobbyError::NotReady);
    }
    let user_ids = members
        .iter()
        .map(|member| member.user_id.clone())
        .collect::<Vec<_>>();
    let first_index = match settings.first_player {
        FirstPlayerPolicy::Creator => members
            .iter()
            .position(|member| member.user_id == creator_user_id),
        FirstPlayerPolicy::Chosen(user_id) => {
            members.iter().position(|member| member.user_id == user_id)
        }
        FirstPlayerPolicy::Random => Some(scale_seed(shuffle_seed, members.len())),
    }
    .ok_or(LobbyError::NotReady)?;
    let rules = generated_rule_profile(settings.board_size, settings.tile_set_count)?;
    let game_id = crate::create_game_for_users_with_rules_in_transaction(
        &*tx,
        &user_ids,
        first_index,
        &rules,
        now,
        shuffle_seed,
        &format!("start-lobby:{lobby_id}"),
        settings.visibility,
    )
    .await?;
    let revision = signed(row, "revision")?;
    let updated = tx
        .update("game_lobbies")
        .value("status", "STARTED")
        .value(
            "revision",
            revision.checked_add(1).ok_or(LobbyError::Invalid)?,
        )
        .value("started_game_id", game_id.to_string())
        .value("updated_at_ms", timestamp_ms(now)?)
        .where_eq("lobby_id", lobby_id)
        .where_eq("status", "OPEN")
        .where_eq("revision", revision)
        .execute(&*tx)
        .await?;
    if updated.len() != 1 {
        return Err(LobbyError::Conflict);
    }
    tx.commit().await?;
    Ok(game_id)
}

// ---- Rematch lobbies -------------------------------------------------------------------------

/// Creates a private rematch lobby for one participant of a completed game.
///
/// The new open lobby is owned by the requester, mirrors the finished game's public settings
/// (board size, tile sets, remaining-tile visibility, and seat count), uses a random first player,
/// and privately invites every other participant. Only public game configuration is read; racks
/// and bag order never leave the canonical aggregate. Lobby creation and all invitations commit
/// atomically.
///
/// # Errors
///
/// Returns [`LobbyError::NotGameParticipant`] for unknown games or non-participants,
/// [`LobbyError::GameNotCompleted`] while the game is still active,
/// [`LobbyError::InvalidSettings`] when the current creation policy no longer admits the
/// finished game's settings, and replay, collision, or persistence failures.
pub async fn create_rematch_lobby(
    db: &dyn Database,
    game_id: GameId,
    requester_user_id: &str,
    policy: GameCreationPolicy,
    now: OffsetDateTime,
    invitation_lifetime: Duration,
) -> Result<String, LobbyError> {
    let mut seats = db
        .select("game_players")
        .where_eq("game_id", game_id.to_string())
        .execute(db)
        .await?
        .iter()
        .map(|row| Ok((signed(row, "seat")?, string(row, "user_id")?)))
        .collect::<Result<Vec<_>, LobbyError>>()?;
    seats.sort();
    if !seats
        .iter()
        .any(|(_, user_id)| user_id == requester_user_id)
    {
        return Err(LobbyError::NotGameParticipant);
    }
    let state = crate::recover_game(db, game_id).await?;
    if state.status != wwmtf_game_domain::GameStatus::Completed {
        return Err(LobbyError::GameNotCompleted);
    }
    let visibility =
        crate::game_visibility_settings(db, game_id)
            .await
            .map_err(|error| match error {
                crate::PresentationError::Database(error) => LobbyError::Database(error),
                _ => LobbyError::Invalid,
            })?;
    let settings = LobbySettings {
        max_players: seats.len(),
        board_size: state.rules.board_size,
        tile_set_count: rematch_tile_set_count(db, game_id, &state.rules).await?,
        first_player: FirstPlayerPolicy::Random,
        visibility,
    };
    let tx = db.begin_transaction().await?;
    let (lobby_id, _token) = create_lobby_in_transaction(
        &*tx,
        requester_user_id,
        &settings,
        policy,
        now,
        invitation_lifetime,
    )
    .await?;
    for (_, user_id) in &seats {
        if user_id != requester_user_id {
            invite_user_in_transaction(&*tx, &lobby_id, requester_user_id, user_id, now).await?;
        }
    }
    tx.commit().await?;
    Ok(lobby_id)
}

/// Recovers the tile-set multiplier from the originating lobby, or from the pinned rule profile
/// for games that did not start from a lobby.
async fn rematch_tile_set_count(
    db: &dyn Database,
    game_id: GameId,
    rules: &wwmtf_game_domain::RuleProfile,
) -> Result<u8, LobbyError> {
    if let Some(row) = db
        .select("game_lobbies")
        .where_eq("started_game_id", game_id.to_string())
        .execute(db)
        .await?
        .first()
    {
        return u8::try_from(unsigned(row, "tile_set_count")?).map_err(|_| LobbyError::Invalid);
    }
    let total = |profile: &wwmtf_game_domain::RuleProfile| {
        profile
            .tiles
            .iter()
            .map(|tile| u32::from(tile.quantity))
            .sum::<u32>()
    };
    let base = total(&wwmtf_game_domain::initial_rule_profile());
    if base == 0 {
        return Err(LobbyError::Invalid);
    }
    u8::try_from((total(rules) / base).max(1)).map_err(|_| LobbyError::Invalid)
}

// ---- End rematch lobbies ---------------------------------------------------------------------

async fn insert_member(
    db: &dyn Database,
    lobby_id: &str,
    user_id: &str,
    seat: usize,
    joined_at_ms: i64,
) -> Result<(), LobbyError> {
    db.insert("game_lobby_members")
        .value("lobby_member_id", format!("{lobby_id}:{user_id}"))
        .value("lobby_id", lobby_id)
        .value("user_id", user_id)
        .value("seat", usize_i64(seat)?)
        .value("joined_at_ms", joined_at_ms)
        .execute(db)
        .await?;
    db.update("lobby_invitations")
        .value("status", "ACCEPTED")
        .where_eq("lobby_id", lobby_id)
        .where_eq("user_id", user_id)
        .where_eq("status", "PENDING")
        .execute(db)
        .await?;
    Ok(())
}

async fn member_rows(db: &dyn Database, lobby_id: &str) -> Result<Vec<LobbyMember>, LobbyError> {
    db.select("game_lobby_members")
        .where_eq("lobby_id", lobby_id)
        .sort("seat", SortDirection::Asc)
        .execute(db)
        .await?
        .iter()
        .map(|row| {
            Ok(LobbyMember {
                user_id: string(row, "user_id")?,
                seat: usize::try_from(unsigned(row, "seat")?).map_err(|_| LobbyError::Invalid)?,
            })
        })
        .collect()
}

fn settings(row: &switchy_database::Row) -> Result<LobbySettings, LobbyError> {
    let chosen = optional_string(row, "chosen_first_user_id")?;
    let first_player = match string(row, "first_player_policy")?.as_str() {
        "RANDOM" => FirstPlayerPolicy::Random,
        "CREATOR" => FirstPlayerPolicy::Creator,
        "CHOSEN" => FirstPlayerPolicy::Chosen(chosen.ok_or(LobbyError::Invalid)?),
        _ => return Err(LobbyError::Invalid),
    };
    Ok(LobbySettings {
        max_players: usize::try_from(unsigned(row, "max_players")?)
            .map_err(|_| LobbyError::Invalid)?,
        board_size: u8::try_from(unsigned(row, "board_size")?).map_err(|_| LobbyError::Invalid)?,
        tile_set_count: u8::try_from(unsigned(row, "tile_set_count")?)
            .map_err(|_| LobbyError::Invalid)?,
        first_player,
        visibility: GameVisibilitySettings {
            show_remaining_tile_count: unsigned(row, "show_remaining_tile_count")? != 0,
            show_remaining_tile_faces: unsigned(row, "show_remaining_tile_faces")? != 0,
        },
    })
}

fn scale_seed(seed: u64, upper: usize) -> usize {
    usize::try_from((u128::from(seed) * upper as u128) >> 64).expect("scaled seed is below upper")
}

fn string(row: &switchy_database::Row, name: &str) -> Result<String, LobbyError> {
    row.get(name)
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .ok_or(LobbyError::Invalid)
}
fn optional_string(row: &switchy_database::Row, name: &str) -> Result<Option<String>, LobbyError> {
    row.get(name)
        .map(|value| value.as_str().map(ToOwned::to_owned))
        .ok_or(LobbyError::Invalid)
}
fn signed(row: &switchy_database::Row, name: &str) -> Result<i64, LobbyError> {
    row.get(name)
        .and_then(|value| value.as_i64())
        .ok_or(LobbyError::Invalid)
}
fn unsigned(row: &switchy_database::Row, name: &str) -> Result<u64, LobbyError> {
    u64::try_from(signed(row, name)?).map_err(|_| LobbyError::Invalid)
}
fn usize_i64(value: usize) -> Result<i64, LobbyError> {
    i64::try_from(value).map_err(|_| LobbyError::Invalid)
}
fn timestamp_ms(timestamp: OffsetDateTime) -> Result<i64, LobbyError> {
    i64::try_from(timestamp.unix_timestamp_nanos() / 1_000_000).map_err(|_| LobbyError::Timestamp)
}
fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut output, byte| {
            write!(output, "{byte:02x}").expect("writing to String is infallible");
            output
        })
}

#[derive(Debug, Error)]
pub enum LobbyError {
    #[error("The game creation policy cannot admit a valid game.")]
    InvalidPolicy,
    #[error("Those lobby settings are outside what this server allows.")]
    InvalidSettings,
    #[error(
        "This lobby is no longer available. It may be full, closed, expired, or you already joined."
    )]
    Unavailable,
    #[error("Only the lobby host can do that.")]
    Unauthorized,
    #[error("You need at least two players to start.")]
    NotReady,
    #[error("We couldn’t find a player with that username.")]
    UnknownUsername,
    #[error("That player has already been invited.")]
    AlreadyInvited,
    #[error("Only players in this game can request a rematch.")]
    NotGameParticipant,
    #[error("A rematch is available after the game ends.")]
    GameNotCompleted,
    #[error("The lobby changed while you were looking. Try again.")]
    Conflict,
    #[error("The lobby data could not be read.")]
    Invalid,
    #[error("A lobby link could not be generated. Try again.")]
    Collision,
    #[error("The time is outside the supported range.")]
    Timestamp,
    #[error(transparent)]
    Rules(#[from] wwmtf_game_domain::RuleProfileError),
    #[error(transparent)]
    GameCreation(#[from] crate::ChallengeError),
    #[error(transparent)]
    Journal(#[from] crate::JournalError),
    #[error(transparent)]
    Database(#[from] switchy_database::DatabaseError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{migrate_app, recover_game, register};
    use futures_lite::future::block_on;

    #[test]
    #[allow(clippy::too_many_lines)]
    fn username_invites_are_private_and_join_the_configured_lobby() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let mut users = Vec::new();
            for name in ["alice", "bob", "carol", "dave"] {
                users.push(
                    register(&*db, name, "correct horse battery staple", now)
                        .await
                        .expect("user"),
                );
            }
            let [alice, bob, carol, dave] = users.as_slice() else {
                panic!("four users")
            };
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");
            let settings = LobbySettings {
                max_players: 3,
                board_size: 17,
                tile_set_count: 2,
                first_player: FirstPlayerPolicy::Creator,
                visibility: GameVisibilitySettings::default(),
            };
            let (id, _) = create_lobby(
                &*db,
                alice,
                settings.clone(),
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("lobby");
            assert!(
                invite_lobby_username(&*db, &id, bob, "carol", now)
                    .await
                    .is_err()
            );
            assert!(
                invite_lobby_username(&*db, &id, alice, "alice", now)
                    .await
                    .is_err()
            );
            assert!(
                invite_lobby_username(&*db, &id, alice, "missing", now)
                    .await
                    .is_err()
            );
            invite_lobby_username(&*db, &id, alice, " @BOB ", now)
                .await
                .expect("invite bob");
            assert!(matches!(
                invite_lobby_username(&*db, &id, alice, "bob", now).await,
                Err(LobbyError::AlreadyInvited)
            ));
            invite_lobby_username(&*db, &id, alice, "carol", now)
                .await
                .expect("invite carol");
            invite_lobby_username(&*db, &id, alice, "dave", now)
                .await
                .expect("invite dave");
            assert!(load_lobby(&*db, &id, bob).await.is_err());
            let pending = crate::dashboard_projection(&*db, bob)
                .await
                .expect("dashboard")
                .pending;
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].kind, "LOBBY_INVITATION");
            assert_eq!(
                load_lobby(&*db, &id, alice)
                    .await
                    .expect("creator view")
                    .invited_usernames,
                ["bob", "carol", "dave"]
            );
            respond_lobby_invitation(&*db, &id, bob, true, policy, now)
                .await
                .expect("accept");
            assert!(
                respond_lobby_invitation(&*db, &id, bob, true, policy, now)
                    .await
                    .is_err()
            );
            let lobby = load_lobby(&*db, &id, bob).await.expect("member view");
            assert_eq!(lobby.settings, settings);
            assert_eq!(lobby.invited_usernames.len(), 0);
            assert_eq!(lobby.usernames[bob], "bob");
            respond_lobby_invitation(&*db, &id, carol, true, policy, now)
                .await
                .expect("third player");
            assert!(
                respond_lobby_invitation(&*db, &id, dave, true, policy, now)
                    .await
                    .is_err()
            );
            respond_lobby_invitation(&*db, &id, dave, false, policy, now)
                .await
                .expect("decline after failed acceptance rolls back");
            assert_eq!(
                crate::dashboard_projection(&*db, dave)
                    .await
                    .expect("dashboard")
                    .pending
                    .len(),
                0
            );
            let game = start_lobby(&*db, &id, alice, policy, now, 17)
                .await
                .expect("start configured game");
            assert_eq!(
                recover_game(&*db, game)
                    .await
                    .expect("recover")
                    .players
                    .len(),
                3
            );
            assert!(
                invite_lobby_username(&*db, &id, alice, "dave", now)
                    .await
                    .is_err()
            );
        });
    }

    #[test]
    fn durable_lobby_identity_joins_only_while_open() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let creator = register(&*db, "durable-creator", "correct horse battery staple", now)
                .await
                .expect("creator");
            let joiner = register(&*db, "durable-joiner", "another correct horse battery", now)
                .await
                .expect("joiner");
            let late = register(&*db, "durable-late", "third correct horse battery", now)
                .await
                .expect("late");
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");
            let (lobby_id, _) = create_lobby(
                &*db,
                &creator,
                LobbySettings {
                    max_players: 4,
                    board_size: 15,
                    tile_set_count: 1,
                    first_player: FirstPlayerPolicy::Creator,
                    visibility: GameVisibilitySettings::default(),
                },
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("lobby creates");
            assert_eq!(
                join_lobby_by_id(&*db, &lobby_id, &joiner, policy, now)
                    .await
                    .expect("durable identity joins"),
                lobby_id
            );
            start_lobby(&*db, &lobby_id, &creator, policy, now, 17)
                .await
                .expect("starts");
            assert!(matches!(
                join_lobby_by_id(&*db, &lobby_id, &late, policy, now).await,
                Err(LobbyError::Unavailable)
            ));
        });
    }

    #[test]
    fn lobby_secrets_are_redacted_and_never_persisted_or_returned_in_authorized_views() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let alice = register(&*db, "alice", "correct horse battery staple", now)
                .await
                .expect("alice");
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");
            let (lobby_id, token) = create_lobby(
                &*db,
                &alice,
                LobbySettings {
                    max_players: 4,
                    board_size: 15,
                    tile_set_count: 1,
                    first_player: FirstPlayerPolicy::Creator,
                    visibility: GameVisibilitySettings::default(),
                },
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("lobby creates");
            let token_debug = format!("{token:?}");
            assert!(!token_debug.contains(token.expose()));
            let row = db
                .select("game_lobbies")
                .where_eq("lobby_id", lobby_id.clone())
                .execute(&*db)
                .await
                .expect("lobby row loads")
                .remove(0);
            let stored = row
                .get("invitation_token_hash")
                .and_then(|value| value.as_str().map(ToOwned::to_owned))
                .expect("hash stored");
            assert_ne!(stored, token.expose());
            let authorized = load_lobby(&*db, &lobby_id, &alice)
                .await
                .expect("authorized view loads");
            assert!(!format!("{authorized:?}").contains(token.expose()));
            assert!(!LobbyError::Unavailable.to_string().contains(token.expose()));
        });
    }

    #[test]
    fn lobby_visibility_settings_persist_and_copy_to_started_game() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let alice = register(
                &*db,
                "visibility-alice",
                "correct horse battery staple",
                now,
            )
            .await
            .expect("alice");
            let bob = register(&*db, "visibility-bob", "another correct horse battery", now)
                .await
                .expect("bob");
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");
            let visibility = GameVisibilitySettings {
                show_remaining_tile_count: true,
                show_remaining_tile_faces: false,
            };
            let (lobby_id, token) = create_lobby(
                &*db,
                &alice,
                LobbySettings {
                    max_players: 4,
                    board_size: 15,
                    tile_set_count: 1,
                    first_player: FirstPlayerPolicy::Creator,
                    visibility,
                },
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("lobby creates");
            assert_eq!(
                load_lobby(&*db, &lobby_id, &alice)
                    .await
                    .expect("lobby loads")
                    .settings
                    .visibility,
                visibility
            );
            join_lobby(&*db, token.expose(), &bob, policy, now)
                .await
                .expect("Bob joins");
            let game_id = start_lobby(&*db, &lobby_id, &alice, policy, now, 4)
                .await
                .expect("game starts");
            assert_eq!(
                crate::game_visibility_settings(&*db, game_id)
                    .await
                    .expect("visibility loads"),
                visibility
            );
        });
    }

    #[test]
    fn three_members_join_and_creator_starts_exactly_once() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let alice = register(&*db, "alice", "correct horse battery staple", now)
                .await
                .expect("alice");
            let bob = register(&*db, "bob", "another correct horse battery", now)
                .await
                .expect("bob");
            let carol = register(&*db, "carol", "third correct horse battery", now)
                .await
                .expect("carol");
            let policy = GameCreationPolicy::new(16, 64, 16).expect("policy");
            let settings = LobbySettings {
                max_players: 8,
                board_size: 21,
                tile_set_count: 2,
                first_player: FirstPlayerPolicy::Creator,
                visibility: GameVisibilitySettings::default(),
            };
            let (lobby_id, token) =
                create_lobby(&*db, &alice, settings, policy, now, Duration::days(1))
                    .await
                    .expect("create");
            assert_eq!(
                join_lobby(&*db, token.expose(), &bob, policy, now)
                    .await
                    .expect("bob joins"),
                lobby_id
            );
            join_lobby(&*db, token.expose(), &carol, policy, now)
                .await
                .expect("carol joins");
            let game_id = start_lobby(&*db, &lobby_id, &alice, policy, now, 7)
                .await
                .expect("starts");
            let state = recover_game(&*db, game_id).await.expect("recovers");
            assert_eq!(state.players.len(), 3);
            assert_eq!(state.active_player, state.players[0]);
            assert_eq!(state.rules.board_size, 21);
            assert_eq!(state.rules.tile_count(), 200);
            assert_eq!(
                start_lobby(&*db, &lobby_id, &alice, policy, now, 9)
                    .await
                    .expect("idempotent"),
                game_id
            );
        });
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn multiplayer_lobby_product_matrix_covers_policies_capacity_leave_cancel_and_large_membership()
    {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let mut users = Vec::new();
            for index in 0..8 {
                users.push(
                    register(
                        &*db,
                        &format!("player-{index}"),
                        &format!("correct horse battery password {index}"),
                        now,
                    )
                    .await
                    .expect("member registers"),
                );
            }
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");

            for (policy_index, first_player) in [
                FirstPlayerPolicy::Creator,
                FirstPlayerPolicy::Random,
                FirstPlayerPolicy::Chosen(users[2].clone()),
            ]
            .into_iter()
            .enumerate()
            {
                let chosen_at_creation = matches!(first_player, FirstPlayerPolicy::Chosen(_));
                let initial_policy = if chosen_at_creation {
                    FirstPlayerPolicy::Creator
                } else {
                    first_player.clone()
                };
                let (lobby_id, token) = create_lobby(
                    &*db,
                    &users[0],
                    LobbySettings {
                        max_players: 8,
                        board_size: 21,
                        tile_set_count: 2,
                        first_player: initial_policy,
                        visibility: GameVisibilitySettings::default(),
                    },
                    policy,
                    now,
                    Duration::days(1),
                )
                .await
                .expect("lobby creates");
                for user in &users[1..] {
                    join_lobby(&*db, token.expose(), user, policy, now)
                        .await
                        .expect("large membership joins");
                }
                if chosen_at_creation {
                    update_lobby_settings(
                        &*db,
                        &lobby_id,
                        &users[0],
                        LobbySettings {
                            max_players: 8,
                            board_size: 21,
                            tile_set_count: 2,
                            first_player: first_player.clone(),
                            visibility: GameVisibilitySettings::default(),
                        },
                        policy,
                        now,
                    )
                    .await
                    .expect("chosen member configured");
                }
                let game_id = start_lobby(
                    &*db,
                    &lobby_id,
                    &users[0],
                    policy,
                    now,
                    u64::try_from(policy_index).expect("index fits") + 17,
                )
                .await
                .expect("manual start succeeds");
                let state = recover_game(&*db, game_id).await.expect("game recovers");
                assert_eq!(state.players.len(), 8);
                match first_player {
                    FirstPlayerPolicy::Creator => assert_eq!(state.active_player, state.players[0]),
                    FirstPlayerPolicy::Chosen(_) => {
                        assert_eq!(state.active_player, state.players[2]);
                    }
                    FirstPlayerPolicy::Random => {
                        assert!(state.players.contains(&state.active_player));
                    }
                }
            }

            let (leave_id, leave_token) = create_lobby(
                &*db,
                &users[0],
                LobbySettings {
                    max_players: 3,
                    board_size: 15,
                    tile_set_count: 1,
                    first_player: FirstPlayerPolicy::Creator,
                    visibility: GameVisibilitySettings::default(),
                },
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("leave lobby creates");
            join_lobby(&*db, leave_token.expose(), &users[1], policy, now)
                .await
                .expect("member joins");
            join_lobby(&*db, leave_token.expose(), &users[2], policy, now)
                .await
                .expect("capacity fills");
            assert!(matches!(
                join_lobby(&*db, leave_token.expose(), &users[3], policy, now).await,
                Err(LobbyError::Unavailable)
            ));
            leave_lobby(&*db, &leave_id, &users[2], now)
                .await
                .expect("member leaves");
            join_lobby(&*db, leave_token.expose(), &users[3], policy, now)
                .await
                .expect("released seat can be joined");

            let (cancel_id, cancel_token) = create_lobby(
                &*db,
                &users[0],
                LobbySettings {
                    max_players: 4,
                    board_size: 15,
                    tile_set_count: 1,
                    first_player: FirstPlayerPolicy::Creator,
                    visibility: GameVisibilitySettings::default(),
                },
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("cancel lobby creates");
            cancel_lobby(&*db, &cancel_id, &users[0], now)
                .await
                .expect("creator cancels");
            assert!(matches!(
                join_lobby(&*db, cancel_token.expose(), &users[1], policy, now).await,
                Err(LobbyError::Unavailable)
            ));
        });
    }

    #[test]
    fn policy_rejects_excessive_settings_and_lobby_capacity() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let alice = register(&*db, "alice", "correct horse battery staple", now)
                .await
                .expect("alice");
            let policy = GameCreationPolicy::new(4, 20, 2).expect("policy");
            let settings = LobbySettings {
                max_players: 5,
                board_size: 15,
                tile_set_count: 1,
                first_player: FirstPlayerPolicy::Random,
                visibility: GameVisibilitySettings::default(),
            };
            assert!(matches!(
                create_lobby(&*db, &alice, settings, policy, now, Duration::days(1)).await,
                Err(LobbyError::InvalidSettings)
            ));
        });
    }

    /// Resigns whichever of `users` currently holds the turn.
    async fn resign(db: &dyn Database, game_id: GameId, users: &[&String], key: &str) {
        let state = recover_game(db, game_id).await.expect("recover");
        let mut active = None;
        for user in users {
            if crate::player_for_user(db, game_id, user).await.ok() == Some(state.active_player) {
                active = Some(user.as_str());
            }
        }
        let user_id = active.expect("one listed user is active");
        crate::submit_game_command(
            db,
            game_id,
            user_id,
            key,
            key,
            state.revision,
            &wwmtf_game_domain::GameCommand::Resign,
            0,
        )
        .await
        .expect("resignation accepted");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn rematch_mirrors_completed_game_and_invites_every_other_player() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let mut users = Vec::new();
            for name in [
                "rematch-alice",
                "rematch-bob",
                "rematch-carol",
                "rematch-mallory",
            ] {
                users.push(
                    register(&*db, name, "correct horse battery staple", now)
                        .await
                        .expect("user"),
                );
            }
            let [alice, bob, carol, mallory] = users.as_slice() else {
                panic!("four users")
            };
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");
            let visibility = GameVisibilitySettings {
                show_remaining_tile_count: true,
                show_remaining_tile_faces: false,
            };
            let (lobby_id, token) = create_lobby(
                &*db,
                alice,
                LobbySettings {
                    max_players: 4,
                    board_size: 17,
                    tile_set_count: 2,
                    first_player: FirstPlayerPolicy::Creator,
                    visibility,
                },
                policy,
                now,
                Duration::days(1),
            )
            .await
            .expect("lobby");
            for user in [bob, carol] {
                join_lobby(&*db, token.expose(), user, policy, now)
                    .await
                    .expect("join");
            }
            let game_id = start_lobby(&*db, &lobby_id, alice, policy, now, 9)
                .await
                .expect("start");

            assert!(matches!(
                create_rematch_lobby(&*db, game_id, bob, policy, now, Duration::days(1)).await,
                Err(LobbyError::GameNotCompleted)
            ));
            resign(&*db, game_id, &[alice, bob, carol], "rematch-first-resigns").await;
            assert!(matches!(
                create_rematch_lobby(&*db, game_id, bob, policy, now, Duration::days(1)).await,
                Err(LobbyError::GameNotCompleted)
            ));
            resign(
                &*db,
                game_id,
                &[alice, bob, carol],
                "rematch-second-resigns",
            )
            .await;
            assert_eq!(
                recover_game(&*db, game_id).await.expect("recover").status,
                wwmtf_game_domain::GameStatus::Completed
            );

            assert!(matches!(
                create_rematch_lobby(&*db, game_id, mallory, policy, now, Duration::days(1)).await,
                Err(LobbyError::NotGameParticipant)
            ));
            assert!(matches!(
                create_rematch_lobby(&*db, GameId::new(), bob, policy, now, Duration::days(1))
                    .await,
                Err(LobbyError::NotGameParticipant)
            ));
            let tight = GameCreationPolicy::new(8, 15, 4).expect("tight policy");
            assert!(matches!(
                create_rematch_lobby(&*db, game_id, bob, tight, now, Duration::days(1)).await,
                Err(LobbyError::InvalidSettings)
            ));
            assert!(
                crate::dashboard_projection(&*db, alice)
                    .await
                    .expect("dashboard")
                    .pending
                    .is_empty(),
                "rejected rematches leave no partial invitations"
            );

            let rematch = create_rematch_lobby(&*db, game_id, bob, policy, now, Duration::days(1))
                .await
                .expect("rematch");
            let lobby = load_lobby(&*db, &rematch, bob).await.expect("creator view");
            assert_eq!(lobby.creator_user_id, *bob);
            assert_eq!(lobby.status, "OPEN");
            assert_eq!(
                lobby.settings,
                LobbySettings {
                    max_players: 3,
                    board_size: 17,
                    tile_set_count: 2,
                    first_player: FirstPlayerPolicy::Random,
                    visibility,
                }
            );
            assert_eq!(lobby.members.len(), 1);
            assert_eq!(lobby.invited_usernames, ["rematch-alice", "rematch-carol"]);
            for user in [alice, carol] {
                let pending = crate::dashboard_projection(&*db, user)
                    .await
                    .expect("dashboard")
                    .pending;
                assert_eq!(pending.len(), 1);
                assert_eq!(pending[0].kind, "LOBBY_INVITATION");
            }
            assert_eq!(
                crate::dashboard_projection(&*db, mallory)
                    .await
                    .expect("dashboard")
                    .pending
                    .len(),
                0
            );
            respond_lobby_invitation(&*db, &rematch, alice, true, policy, now)
                .await
                .expect("alice accepts");
            respond_lobby_invitation(&*db, &rematch, carol, true, policy, now)
                .await
                .expect("carol accepts");
            let second = start_lobby(&*db, &rematch, bob, policy, now, 3)
                .await
                .expect("rematch starts");
            let state = recover_game(&*db, second).await.expect("recover rematch");
            assert_eq!(state.players.len(), 3);
            assert_eq!(state.rules.board_size, 17);
            assert_eq!(
                crate::game_visibility_settings(&*db, second)
                    .await
                    .expect("visibility"),
                visibility
            );
        });
    }

    #[test]
    fn rematch_of_a_challenge_game_derives_a_single_tile_set() {
        block_on(async {
            let db = switchy_database_connection::builder()
                .turso()
                .with_in_memory()
                .build()
                .await
                .expect("db");
            migrate_app(&*db).await.expect("migrate");
            let now = OffsetDateTime::UNIX_EPOCH;
            let alice = register(&*db, "challenge-alice", "correct horse battery staple", now)
                .await
                .expect("alice");
            let bob = register(&*db, "challenge-bob", "correct horse battery staple", now)
                .await
                .expect("bob");
            let challenge = crate::create_challenge(&*db, &alice, &bob, now)
                .await
                .expect("challenge");
            let game_id = crate::accept_challenge(&*db, &challenge, &bob, now, 5)
                .await
                .expect("accept");
            resign(&*db, game_id, &[&alice, &bob], "challenge-resigns").await;
            let policy = GameCreationPolicy::new(8, 32, 4).expect("policy");
            let rematch =
                create_rematch_lobby(&*db, game_id, &alice, policy, now, Duration::days(1))
                    .await
                    .expect("rematch");
            let lobby = load_lobby(&*db, &rematch, &alice).await.expect("lobby");
            assert_eq!(lobby.settings.max_players, 2);
            assert_eq!(lobby.settings.board_size, 15);
            assert_eq!(lobby.settings.tile_set_count, 1);
            assert_eq!(lobby.invited_usernames, ["challenge-bob"]);
        });
    }
}
