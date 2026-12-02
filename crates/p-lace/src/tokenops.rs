//! Tokens as operations of the core (SPEC 5.3): who may make, list and revoke which, and how a presented token becomes
//! a caller. The secret is returned once and never stored.

use jiff::Timestamp;

use crate::error::{Code, Refusal, Result};
use crate::model::{Actor, Credential, Surface};
use crate::ops::Core;
use crate::store::Store;
use crate::token::{Scope, TokenRecord, TokenView, generate, person_actor, verify, view};

/// Most tokens the register holds (a proposal; the SPEC names none).
pub const MAX_TOKENS: usize = 10_000;

impl<S: Store> Core<S> {
    /// May `actor` use the token routes at all: a person through the proxy or the socket, never a token.
    fn token_caller(actor: &Actor) -> Result<()> {
        if actor.credential == Credential::Full && matches!(actor.surface, Surface::Web | Surface::Cli) {
            Ok(())
        } else {
            Err(Refusal::not_allowed("tokens are managed by a person through the proxy or the local socket").into())
        }
    }

    /// Make a token. `read` and `host:<resource>` tokens: server administrators; a `person:<login>` token: that person,
    /// for themselves. Returns the secret (to be shown once) and the record.
    ///
    /// # Errors
    /// `not-allowed`; `invalid` (an end that is not in the future, a scope that names nothing valid, too many tokens);
    /// `unknown-resource` for a host token of a resource that does not exist.
    pub fn token_create(
        &self,
        actor: &Actor,
        scope: Scope,
        expires: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<(String, TokenRecord)> {
        Self::token_caller(actor)?;
        match &scope {
            Scope::Read | Scope::Host { .. } => self.require_server_admin(actor)?,
            Scope::Person { login } if *login == actor.login => {}
            Scope::Person { .. } => {
                return Err(Refusal::not_allowed("a person token is made by that person for themselves").into());
            }
        }
        if expires.is_some_and(|e| e <= now) {
            return Err(Refusal::invalid("expires", "is not in the future").into());
        }
        if let Scope::Host { resource } = &scope {
            self.resource(resource)?;
        }
        let (secret, record) = generate(scope, &actor.login, now, expires)?;
        self.store.transaction(|tx| {
            if tx.tokens()?.len() >= MAX_TOKENS {
                return Err(Refusal::invalid("tokens", "there are too many").into());
            }
            tx.put_token(record.clone())?;
            Ok(())
        })?;
        Ok((secret, record))
    }

    /// The tokens the caller may see: every one for an administrator, else the caller's own person tokens, each with
    /// "groups as of" for a person token.
    ///
    /// # Errors
    /// `not-allowed`.
    pub fn token_list(&self, actor: &Actor) -> Result<Vec<TokenView>> {
        Self::token_caller(actor)?;
        let admin = self.is_server_admin_actor(actor);
        self.store.transaction(|tx| {
            tx.tokens()?
                .iter()
                .filter(|r| admin || matches!(&r.scope, Scope::Person { login } if *login == actor.login))
                .map(|r| {
                    let owner = match &r.scope {
                        Scope::Person { login } => tx.person(login)?,
                        _ => None,
                    };
                    Ok(view(r, owner.as_ref()))
                })
                .collect()
        })
    }

    /// Revoke a token: an administrator any, a person their own person tokens.
    ///
    /// # Errors
    /// `not-allowed`; `unknown-resource` (member `token`) for an id that is none.
    pub fn token_revoke(&self, actor: &Actor, id: &str) -> Result<()> {
        Self::token_caller(actor)?;
        let admin = self.is_server_admin_actor(actor);
        self.store.transaction(|tx| {
            let Some(rec) = tx.tokens()?.into_iter().find(|r| r.id == id) else {
                return Err(Refusal::new(Code::UnknownResource, "token", "does not exist").into());
            };
            let own = matches!(&rec.scope, Scope::Person { login } if *login == actor.login);
            if !admin && !own {
                return Err(Refusal::not_allowed("not your token").into());
            }
            tx.remove_token(id)?;
            Ok(())
        })
    }

    /// The record a presented token belongs to, if it is a token of this register and has not expired.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn token_authenticate(&self, presented: &str, now: Timestamp) -> Result<Option<TokenRecord>> {
        let records = self.store.transaction(|tx| tx.tokens())?;
        Ok(verify(presented, &records, now).cloned())
    }

    /// The caller of a person token: its owner with the groups of their last proxy visit if recent enough (SPEC 5.3).
    /// `None` if the owner is not known any more, or their login is not one place takes.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn person_token_actor(&self, login: &str, now: Timestamp) -> Result<Option<Actor>> {
        if crate::validate::login(login, "login").is_err() {
            return Ok(None);
        }
        let max = self.policy.groups_max_age;
        Ok(self.store.transaction(|tx| tx.person(login))?.map(|p| person_actor(&p, now, max)))
    }
}
