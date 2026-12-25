//! Push notifications to players' phones: your turn, a finished game, a game
//! invitation.
//!
//! The mobile apps register with a push provider (`hyperchad_notifications`)
//! and send the registration with every page request, in
//! [`REGISTRATION_HEADER`] as `provider:token`. The server keeps it for
//! whoever is signed in ([`remember_registration`]), moving it when someone
//! else signs in on the phone, and forgets it when they sign out. A
//! [`PushNotifier`] sends with `hyperchad_push`, off the request, and forgets
//! registrations the provider says are dead.

use std::sync::Arc;

use hyperchad::router::RouteRequest;
use hyperchad_push::{Message, Push, Registration};
use switchy_database::{Database, query::FilterableQuery as _};
use time::OffsetDateTime;
use wwmtf_game_domain::{GameCommand, GameId, GameState, GameStatus, PlayerId};

/// The request header the mobile apps send their push registration in.
pub const REGISTRATION_HEADER: &str = "x-push-registration";

/// The phone's push registration a request carries, if any.
#[must_use]
pub fn request_registration(request: &RouteRequest) -> Option<Registration> {
    let value = request
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(REGISTRATION_HEADER))
        .map(|(_, value)| value.trim())?;
    let (provider, token) = value.split_once(':')?;
    let valid = |text: &str, max: usize| {
        !text.is_empty() && text.len() <= max && text.bytes().all(|b| b.is_ascii_graphic())
    };
    (valid(provider, 32) && valid(token, 4096)).then(|| Registration {
        provider: provider.to_owned(),
        token: token.to_owned(),
    })
}

fn registration_key(registration: &Registration) -> String {
    format!("{}:{}", registration.provider, registration.token)
}

/// Keeps the push registration `request` carries for `user_id`, the signed-in
/// player, replacing whoever had it. Failures are logged: push is a nicety.
pub async fn remember_registration(
    db: &dyn Database,
    request: &RouteRequest,
    user_id: &str,
    now: OffsetDateTime,
) {
    let Some(registration) = request_registration(request) else {
        return;
    };
    let key = registration_key(&registration);
    let current = db
        .select("push_registrations")
        .where_eq("registration_key", key.as_str())
        .execute_first(db)
        .await;
    if let Ok(Some(row)) = &current
        && row
            .get("user_id")
            .and_then(|value| value.as_str().map(str::to_owned))
            == Some(user_id.to_owned())
    {
        return;
    }
    let updated_at_ms = i64::try_from(now.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX);
    let result = db
        .upsert("push_registrations")
        .where_eq("registration_key", key.as_str())
        .value("registration_key", key.as_str())
        .value("provider", registration.provider.as_str())
        .value("token", registration.token.as_str())
        .value("user_id", user_id)
        .value("updated_at_ms", updated_at_ms)
        .execute(db)
        .await;
    if let Err(error) = result {
        log::warn!("push: could not keep a registration: {error}");
    }
}

/// Forgets the push registration `request` carries: its phone signed out.
pub async fn forget_request_registration(db: &dyn Database, request: &RouteRequest) {
    if let Some(registration) = request_registration(request) {
        forget(db, &[registration]).await;
    }
}

async fn forget(db: &dyn Database, registrations: &[Registration]) {
    for registration in registrations {
        let result = db
            .delete("push_registrations")
            .where_eq("registration_key", registration_key(registration))
            .execute(db)
            .await;
        if let Err(error) = result {
            log::warn!("push: could not forget a registration: {error}");
        }
    }
}

async fn registrations_for(db: &dyn Database, user_id: &str) -> Vec<Registration> {
    let rows = match db
        .select("push_registrations")
        .where_eq("user_id", user_id)
        .execute(db)
        .await
    {
        Ok(rows) => rows,
        Err(error) => {
            log::warn!("push: could not load registrations: {error}");
            return Vec::new();
        }
    };
    rows.iter()
        .filter_map(|row| {
            Some(Registration {
                provider: row.get("provider")?.as_str()?.to_owned(),
                token: row.get("token")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

/// A player's name as others see it.
async fn display_name(db: &dyn Database, user_id: &str) -> String {
    if let Ok(Some(profile)) = crate::load_profile(db, user_id).await {
        return profile.display_name;
    }
    db.select("users")
        .where_eq("user_id", user_id)
        .execute_first(db)
        .await
        .ok()
        .flatten()
        .and_then(|row| {
            row.get("username_display")
                .and_then(|value| value.as_str().map(str::to_owned))
        })
        .unwrap_or_else(|| "Someone".to_owned())
}

/// The user each of a game's players is.
async fn game_users(db: &dyn Database, game_id: GameId) -> Vec<(String, String)> {
    let rows = db
        .select("game_players")
        .where_eq("game_id", game_id.to_string())
        .execute(db)
        .await
        .unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            Some((
                row.get("game_player_id")?.as_str()?.to_owned(),
                row.get("user_id")?.as_str()?.to_owned(),
            ))
        })
        .collect()
}

fn user_of<'a>(users: &'a [(String, String)], player: &PlayerId) -> Option<&'a str> {
    let player = player.as_uuid().to_string();
    users
        .iter()
        .find(|(id, _)| *id == player)
        .map(|(_, user)| user.as_str())
}

/// What a notification about a game says, for the phone.
/// The id of the notifications about `game_id`: a new one replaces the last.
fn game_notification(game_id: GameId) -> String {
    format!("game-{game_id}")
}

/// The id of the invitation to `lobby_id`.
fn lobby_notification(lobby_id: &str) -> String {
    format!("lobby-{lobby_id}")
}

fn game_message(game_id: GameId, title: String, body: String, channel: &str) -> Message {
    Message {
        // One notification per game: a newer one replaces it.
        id: Some(game_notification(game_id)),
        title: Some(title),
        body: Some(body),
        page: Some(format!("/games/{game_id}")),
        channel: Some(channel.to_owned()),
        group: Some("games".to_owned()),
        ..Message::default()
    }
}

/// The Android notification channels the apps define, by id.
pub mod channels {
    /// Your turn, and finished games.
    pub const TURNS: &str = "turns";
    /// Invitations to games.
    pub const INVITATIONS: &str = "invitations";
}

/// Sends players' phones notifications, off the request that caused them.
pub struct PushNotifier {
    push: Push,
    database: Arc<dyn Database>,
    runtime: tokio::runtime::Handle,
}

impl std::fmt::Debug for PushNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushNotifier")
            .field("push", &self.push)
            .finish_non_exhaustive()
    }
}

impl PushNotifier {
    /// Sends with `push`'s backends, on `runtime`.
    #[must_use]
    pub fn new(push: Push, database: Arc<dyn Database>, runtime: tokio::runtime::Handle) -> Self {
        Self {
            push,
            database,
            runtime,
        }
    }

    /// Sends `message` to every phone of each of `user_ids`, in the
    /// background.
    pub fn notify(self: &Arc<Self>, user_ids: Vec<String>, message: Message) {
        let notifier = self.clone();
        self.runtime.spawn(async move {
            notifier.send(&user_ids, &message).await;
        });
    }

    async fn send(&self, user_ids: &[String], message: &Message) {
        for user_id in user_ids {
            let registrations = registrations_for(&*self.database, user_id).await;
            let registrations = registrations
                .into_iter()
                .filter(|registration| self.push.supports(&registration.provider))
                .collect::<Vec<_>>();
            let gone = self.push.send_all(&registrations, message).await;
            forget(&*self.database, &gone).await;
        }
    }

    /// After `actor_user_id`'s `command` in `game_id` left it as `state`:
    /// clears the actor's notification about the game (they've had their
    /// turn, perhaps on another device), and tells the next player it's their
    /// turn, or everyone else the game is over.
    pub fn game_changed(
        self: &Arc<Self>,
        game_id: GameId,
        actor_user_id: &str,
        command: &GameCommand,
        state: &GameState,
    ) {
        let notifier = self.clone();
        let actor_user_id = actor_user_id.to_owned();
        let command = command.clone();
        let state = state.clone();
        self.runtime.spawn(async move {
            let clear = Message::clear(game_notification(game_id));
            notifier
                .send(std::slice::from_ref(&actor_user_id), &clear)
                .await;
            let db = &*notifier.database;
            let users = game_users(db, game_id).await;
            let actor = display_name(db, &actor_user_id).await;
            if state.status == GameStatus::Completed {
                let others = users
                    .iter()
                    .map(|(_, user)| user.clone())
                    .filter(|user| *user != actor_user_id)
                    .collect::<Vec<_>>();
                let mut leaders = Vec::new();
                for leader in &state.leaders {
                    if let Some(user) = user_of(&users, leader) {
                        leaders.push(display_name(db, user).await);
                    }
                }
                let body = match leaders.as_slice() {
                    [] => "The game is over.".to_owned(),
                    [winner] => format!("{winner} won."),
                    _ => format!("A tie between {}.", leaders.join(" and ")),
                };
                let message = game_message(game_id, "Game over".to_owned(), body, channels::TURNS);
                notifier.send(&others, &message).await;
                return;
            }
            let Some(next) = user_of(&users, &state.active_player) else {
                return;
            };
            if next == actor_user_id {
                return;
            }
            let did = match command {
                GameCommand::Play { .. } => format!("{actor} played"),
                GameCommand::Exchange { .. } => format!("{actor} exchanged tiles"),
                GameCommand::Pass => format!("{actor} passed"),
                GameCommand::Resign => format!("{actor} resigned"),
            };
            let message = game_message(
                game_id,
                "Your turn".to_owned(),
                format!("{did}. It's your move."),
                channels::TURNS,
            );
            notifier.send(&[next.to_owned()], &message).await;
        });
    }

    /// After `starter_user_id` started `game_id`: tells the first player it's
    /// their turn, if that's someone else.
    pub fn game_started(self: &Arc<Self>, game_id: GameId, starter_user_id: &str) {
        let notifier = self.clone();
        let starter_user_id = starter_user_id.to_owned();
        self.runtime.spawn(async move {
            let db = &*notifier.database;
            let Ok(state) = crate::recover_game(db, game_id).await else {
                return;
            };
            let users = game_users(db, game_id).await;
            let Some(first) = user_of(&users, &state.active_player) else {
                return;
            };
            if first == starter_user_id {
                return;
            }
            let starter = display_name(db, &starter_user_id).await;
            let message = game_message(
                game_id,
                "Your turn".to_owned(),
                format!("{starter} started a game. You go first."),
                channels::TURNS,
            );
            notifier.send(&[first.to_owned()], &message).await;
        });
    }

    /// After `user_id` answered their invitation to `lobby_id`: clears it from
    /// their phones, wherever they answered it.
    pub fn invitation_answered(self: &Arc<Self>, lobby_id: &str, user_id: &str) {
        self.notify(
            vec![user_id.to_owned()],
            Message::clear(lobby_notification(lobby_id)),
        );
    }

    /// After `from_user_id` invited `to_user_id` to `lobby_id`.
    pub fn invited(self: &Arc<Self>, lobby_id: &str, from_user_id: &str, to_user_id: &str) {
        let notifier = self.clone();
        let lobby_id = lobby_id.to_owned();
        let from_user_id = from_user_id.to_owned();
        let to_user_id = to_user_id.to_owned();
        self.runtime.spawn(async move {
            let inviter = display_name(&*notifier.database, &from_user_id).await;
            let message = Message {
                id: Some(lobby_notification(&lobby_id)),
                title: Some("Game invitation".to_owned()),
                body: Some(format!("{inviter} invited you to a game.")),
                page: Some(format!("/lobbies/{lobby_id}")),
                channel: Some(channels::INVITATIONS.to_owned()),
                ..Message::default()
            };
            notifier.send(&[to_user_id], &message).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex},
        time::Duration,
    };

    use async_trait::async_trait;
    use futures_lite::future::block_on;
    use hyperchad::router::{RequestInfo, RouteRequest};
    use hyperchad_push::{Backend, Error, Message, Outcome, Push, Registration};
    use switchy_database::Database;
    use time::OffsetDateTime;
    use wwmtf_game_domain::GameCommand;

    use super::{
        PushNotifier, REGISTRATION_HEADER, forget_request_registration, registrations_for,
        remember_registration, request_registration,
    };

    /// Records what it sends; the token `dead` is gone.
    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<(String, Message)>>>);

    #[async_trait]
    impl Backend for Recorder {
        fn provider(&self) -> &'static str {
            "test"
        }

        async fn send(&self, token: &str, message: &Message) -> Result<Outcome, Error> {
            self.0
                .lock()
                .unwrap()
                .push((token.to_owned(), message.clone()));
            Ok(if token == "dead" {
                Outcome::Gone
            } else {
                Outcome::Delivered
            })
        }
    }

    async fn database() -> Arc<dyn Database> {
        let db: Arc<dyn Database> = switchy_database_connection::builder()
            .turso()
            .with_in_memory()
            .build()
            .await
            .expect("Turso opens")
            .into();
        crate::migrate_app(&*db).await.expect("migrations run");
        db
    }

    fn phone(token: &str) -> RouteRequest {
        request(Some(&format!("test:{token}")))
    }

    #[test]
    fn a_phone_belongs_to_whoever_signed_in_on_it_last_until_it_signs_out() {
        block_on(async {
            let db = database().await;
            let now = OffsetDateTime::UNIX_EPOCH;
            remember_registration(&*db, &phone("p1"), "alice", now).await;
            remember_registration(&*db, &phone("p1"), "alice", now).await;
            remember_registration(&*db, &phone("p2"), "alice", now).await;
            remember_registration(&*db, &request(None), "alice", now).await;
            assert_eq!(registrations_for(&*db, "alice").await.len(), 2);

            remember_registration(&*db, &phone("p1"), "bob", now).await;
            let alices = registrations_for(&*db, "alice").await;
            assert_eq!(alices.len(), 1);
            assert_eq!(alices[0].token, "p2");
            assert_eq!(
                registrations_for(&*db, "bob").await,
                vec![Registration {
                    provider: "test".to_owned(),
                    token: "p1".to_owned()
                }]
            );

            forget_request_registration(&*db, &phone("p1")).await;
            assert_eq!(registrations_for(&*db, "bob").await, Vec::new());
        });
    }

    #[test]
    fn the_next_player_hears_its_their_turn_and_dead_phones_are_forgotten() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        block_on(async {
            let db = database().await;
            let now = OffsetDateTime::UNIX_EPOCH;
            let alice = crate::register(&*db, "alice", "correct horse battery staple", now)
                .await
                .unwrap();
            let bob = crate::register(&*db, "bob", "another correct horse battery", now)
                .await
                .unwrap();
            let challenge = crate::create_challenge(&*db, &alice, &bob, now)
                .await
                .unwrap();
            let game_id = crate::accept_challenge(&*db, &challenge, &bob, now, 9)
                .await
                .unwrap();
            let state = crate::recover_game(&*db, game_id).await.unwrap();
            let (first, second) = if crate::player_for_user(&*db, game_id, &alice).await.unwrap()
                == state.active_player
            {
                (alice.clone(), bob.clone())
            } else {
                (bob.clone(), alice.clone())
            };
            remember_registration(&*db, &phone("second-phone"), &second, now).await;
            remember_registration(&*db, &phone("dead"), &second, now).await;
            remember_registration(&*db, &phone("first-phone"), &first, now).await;

            let recorder = Recorder::default();
            let notifier = Arc::new(PushNotifier::new(
                Push::new().with_backend(recorder.clone()),
                db.clone(),
                runtime.handle().clone(),
            ));
            let state = crate::submit_game_command(
                &*db,
                game_id,
                &first,
                "pass-1",
                "pass-idem-1",
                state.revision,
                &GameCommand::Pass,
                0,
            )
            .await
            .unwrap();
            notifier.game_changed(game_id, &first, &GameCommand::Pass, &state);

            let mut waited = Duration::ZERO;
            while recorder.0.lock().unwrap().len() < 3 && waited < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
                waited += Duration::from_millis(20);
            }
            // The dead phone is forgotten after the send.
            std::thread::sleep(Duration::from_millis(200));
            let sent = recorder.0.lock().unwrap().clone();
            let to = |token: &str| {
                sent.iter()
                    .filter(|(sent_to, _)| sent_to == token)
                    .map(|(_, message)| message.clone())
                    .collect::<Vec<_>>()
            };
            assert_eq!(sent.len(), 3, "{sent:?}");

            // The player who passed has had their turn: their notification
            // about the game goes, silently.
            let cleared = to("first-phone");
            assert_eq!(cleared.len(), 1, "{sent:?}");
            assert_eq!(cleared[0].title, None);
            assert_eq!(
                cleared[0].to_data(),
                BTreeMap::from([("clear".to_owned(), format!("game-{game_id}"))])
            );

            assert_eq!(to("dead").len(), 1, "{sent:?}");
            let told = to("second-phone");
            assert_eq!(told.len(), 1, "{sent:?}");
            let message = &told[0];
            assert_eq!(message.id, Some(format!("game-{game_id}")));
            assert_eq!(message.title.as_deref(), Some("Your turn"));
            assert_eq!(message.page, Some(format!("/games/{game_id}")));
            assert_eq!(message.channel.as_deref(), Some("turns"));
            assert!(
                message
                    .body
                    .as_deref()
                    .unwrap_or_default()
                    .contains("passed"),
                "{message:?}"
            );
            let left = registrations_for(&*db, &second).await;
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].token, "second-phone");
        });
    }

    #[test]
    fn answering_an_invitation_clears_it_from_every_phone() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        block_on(async {
            let db = database().await;
            let now = OffsetDateTime::UNIX_EPOCH;
            let bob = crate::register(&*db, "bob", "another correct horse battery", now)
                .await
                .unwrap();
            remember_registration(&*db, &phone("phone"), &bob, now).await;
            remember_registration(&*db, &phone("tablet"), &bob, now).await;

            let recorder = Recorder::default();
            let notifier = Arc::new(PushNotifier::new(
                Push::new().with_backend(recorder.clone()),
                db.clone(),
                runtime.handle().clone(),
            ));
            notifier.invitation_answered("lobby-7", &bob);

            let mut waited = Duration::ZERO;
            while recorder.0.lock().unwrap().len() < 2 && waited < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
                waited += Duration::from_millis(20);
            }
            let mut sent = recorder.0.lock().unwrap().clone();
            sent.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(
                sent,
                vec![
                    ("phone".to_owned(), Message::clear("lobby-lobby-7")),
                    ("tablet".to_owned(), Message::clear("lobby-lobby-7")),
                ]
            );
        });
    }

    fn request(value: Option<&str>) -> RouteRequest {
        let mut request = RouteRequest::from_path("/", RequestInfo::default());
        request.headers = value.map_or_default(|value| {
            BTreeMap::from([(REGISTRATION_HEADER.to_owned(), value.to_owned())])
        });
        request
    }

    #[test]
    fn requests_carry_a_provider_and_token() {
        let registration = request_registration(&request(Some("fcm:abc:def"))).unwrap();
        assert_eq!(registration.provider, "fcm");
        assert_eq!(registration.token, "abc:def");
        assert!(request_registration(&request(None)).is_none());
        assert!(request_registration(&request(Some("fcm"))).is_none());
        assert!(request_registration(&request(Some(":abc"))).is_none());
        assert!(request_registration(&request(Some("fcm:"))).is_none());
        assert!(request_registration(&request(Some("fcm:a b"))).is_none());
    }
}
