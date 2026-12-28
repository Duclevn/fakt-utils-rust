//! Lookups in the Peppol network and searches of its Directory: what was asked last, and what came back.
//!
//! Nothing is sent but on [`Lookups::look_up`], [`Lookups::search`] and [`Lookups::more`], and nothing but
//! the text the user typed and the filters. What comes back is about a participant, not about the open
//! invoice; whether the two go together is worked out anew by whoever shows it.

use crate::background::guarded;
use crate::why::Why;
use fakt_core::peppol::{BillingCapability, Environment, LookupResult, ParticipantId, Service, Status, parse_participant_id};
use fakt_core::peppol_directory::{DirectoryMatch, DirectoryQuery, DirectorySearchResult, DirectoryService, DirectoryStatus, MAX_PAGE_INDEX, PAGE_SIZE};
use fakt_core::peppol_network::HelgerNetworkClient;
use std::sync::Arc;
use std::time::SystemTime;

/// The two services. Both calls wait for the network.
pub trait Network: Send + Sync {
    fn look_up(&self, participant: &ParticipantId, environment: Environment) -> LookupResult;
    fn search(&self, query: &DirectoryQuery, environment: Environment) -> DirectorySearchResult;
}

/// The public ones.
pub struct Live;

impl Network for Live {
    fn look_up(&self, participant: &ParticipantId, environment: Environment) -> LookupResult {
        Service::new(HelgerNetworkClient::default()).lookup(participant, environment)
    }
    fn search(&self, query: &DirectoryQuery, environment: Environment) -> DirectorySearchResult {
        DirectoryService::default().search(query, environment)
    }
}

/// A part of a lookup's result.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Overview,
    Smp,
    Card,
    Documents,
}

/// The lookup of one participant, in both environments.
pub struct Lookup {
    number: u64,
    pub participant: ParticipantId,
    answers: [Option<LookupResult>; 2],
    pub environment: Environment,
    pub tab: Tab,
    /// It was opened from the results of a search, which are still there.
    pub is_from_search: bool,
}

impl Lookup {
    pub fn answer(&self, environment: Environment) -> Option<&LookupResult> {
        self.answers[environment as usize].as_ref()
    }
    pub fn is_running(&self) -> bool {
        self.answers.iter().any(Option::is_none)
    }
    /// When the last answer came; nothing while it runs.
    pub fn checked_at(&self) -> Option<SystemTime> {
        self.answers.iter().map(|a| a.as_ref().map(|a| a.checked_at)).collect::<Option<Vec<_>>>()?.into_iter().max()
    }
    pub fn is_registered_nowhere(&self) -> bool {
        self.answers.iter().all(|a| a.as_ref().is_some_and(|a| a.status == Status::NotRegistered))
    }
}

/// What one environment's Directory answered so far.
pub struct Found {
    /// The last page that counts; its matches are in `matches`.
    pub last: DirectorySearchResult,
    pub matches: Vec<DirectoryMatch>,
    /// How many pages were loaded. Rows are not counted: a page can hold fewer than it stands for.
    pages: usize,
    pub is_loading: bool,
    /// Why the next page did not come.
    pub problem: Option<DirectorySearchResult>,
}

impl Found {
    fn new(mut page: DirectorySearchResult) -> Found {
        let matches = std::mem::take(&mut page.matches);
        Found { last: page, matches, pages: 1, is_loading: false, problem: None }
    }
    /// How many results the next page can hold; none when there is no next page.
    pub fn next_page(&self) -> usize {
        let loaded = self.pages * PAGE_SIZE;
        if self.last.status != DirectoryStatus::Found || self.matches.is_empty() || self.pages > MAX_PAGE_INDEX {
            return 0;
        }
        self.last.servable_count().saturating_sub(loaded).min(PAGE_SIZE)
    }
    /// The Directory has more, and gives no more.
    pub fn is_cut(&self) -> bool {
        self.next_page() == 0 && self.last.total_count > self.last.servable_count()
    }
}

/// A search of both Directories.
pub struct Search {
    number: u64,
    pub query: DirectoryQuery,
    found: [Option<Found>; 2],
    pub environment: Environment,
}

impl Search {
    pub fn found(&self, environment: Environment) -> Option<&Found> {
        self.found[environment as usize].as_ref()
    }
    pub fn is_running(&self) -> bool {
        self.found.iter().any(Option::is_none)
    }
    pub fn searched_at(&self) -> Option<SystemTime> {
        self.found.iter().map(|f| f.as_ref().map(|f| f.last.checked_at)).collect::<Option<Vec<_>>>()?.into_iter().max()
    }
}

/// An answer from another thread. Only [`Lookups::accept`] decides whether it still counts.
pub struct Answer {
    number: u64,
    environment: Environment,
    what: What,
}

enum What {
    Lookup(LookupResult),
    Page(DirectorySearchResult),
}

/// What an answer brought, for the window to say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arrival {
    /// It was about something that is gone, or is a part of what is to come.
    Quiet,
    LookedUp,
    Searched,
    /// The next page of an environment came, or did not.
    More(Environment),
}

/// Why nothing was sent.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Refusal {
    Busy,
    /// The text cannot be asked for.
    Text(Why),
}

type Deliver = Arc<dyn Fn(Answer) + Send + Sync>;

/// The last lookup and the last search. One of each can run at a time.
pub struct Lookups {
    network: Arc<dyn Network>,
    deliver: Deliver,
    numbers: u64,
    lookup: Option<Lookup>,
    search: Option<Search>,
    is_search_shown: bool,
}

impl Lookups {
    /// `deliver` gets every answer, on another thread.
    pub fn new(network: impl Network + 'static, deliver: impl Fn(Answer) + Send + Sync + 'static) -> Lookups {
        Lookups { network: Arc::new(network), deliver: Arc::new(deliver), numbers: 0, lookup: None, search: None, is_search_shown: false }
    }

    /// The lookup on screen.
    pub fn lookup(&self) -> Option<&Lookup> {
        self.lookup.as_ref().filter(|_| !self.is_search_shown)
    }
    pub fn lookup_mut(&mut self) -> Option<&mut Lookup> {
        self.lookup.as_mut().filter(|_| !self.is_search_shown)
    }
    /// The search on screen.
    pub fn search_shown(&self) -> Option<&Search> {
        self.search.as_ref().filter(|_| self.is_search_shown)
    }
    /// The search on screen, or the one a lookup on screen was opened from.
    pub fn last_search(&self) -> Option<&Search> {
        self.search.as_ref()
    }
    pub fn is_looking_up(&self) -> bool {
        self.lookup.as_ref().is_some_and(Lookup::is_running)
    }
    pub fn is_searching(&self) -> bool {
        self.search.as_ref().is_some_and(Search::is_running)
    }

    /// Shows the answer of the other environment.
    pub fn choose(&mut self, environment: Environment) {
        if let Some(search) = self.search.as_mut().filter(|_| self.is_search_shown) {
            search.environment = environment;
        } else if let Some(lookup) = &mut self.lookup {
            lookup.environment = environment;
        }
    }

    /// Asks both networks about a participant, now.
    pub fn look_up(&mut self, text: &str, from_search: bool) -> Result<(), Refusal> {
        if self.is_looking_up() {
            return Err(Refusal::Busy);
        }
        let participant = parse_participant_id(text).map_err(|e| Refusal::Text(e.into()))?;
        self.numbers += 1;
        let search = self.search.as_ref().filter(|_| from_search);
        // A match of the Test Directory is looked at in Test first.
        let environment = search.map_or(Environment::Production, |s| s.environment);
        self.lookup = Some(Lookup {
            number: self.numbers,
            participant: participant.clone(),
            answers: [None, None],
            environment,
            tab: Tab::default(),
            is_from_search: search.is_some(),
        });
        self.is_search_shown = false;
        for environment in Environment::ALL {
            let participant = participant.clone();
            let failed = move |message| LookupResult {
                environment,
                status: Status::LookupFailed,
                billing_capability: BillingCapability::Unknown,
                checked_at: SystemTime::now(),
                message,
                discovery_details: Default::default(),
            };
            self.ask(self.numbers, environment, move |network| network.look_up(&participant, environment), failed, What::Lookup);
        }
        Ok(())
    }

    /// Searches both Directories, now.
    pub fn search(&mut self, text: &str, country: &str, billing: bool) -> Result<(), Refusal> {
        if self.is_searching() {
            return Err(Refusal::Busy);
        }
        let query = DirectoryQuery::new(text, country, billing, 0).map_err(|e| Refusal::Text(e.into()))?;
        self.numbers += 1;
        self.search = Some(Search { number: self.numbers, query: query.clone(), found: [None, None], environment: Environment::Production });
        self.is_search_shown = true;
        if let Some(lookup) = &mut self.lookup {
            lookup.is_from_search = false;
        }
        for environment in Environment::ALL {
            self.ask_page(query.clone(), environment);
        }
        Ok(())
    }

    /// Asks for the next page of the environment on screen.
    pub fn more(&mut self) {
        let Some(search) = self.search.as_mut().filter(|_| self.is_search_shown) else { return };
        let (number, environment) = (search.number, search.environment);
        let query = search.query.clone();
        let Some(found) = search.found[environment as usize].as_mut().filter(|f| !f.is_loading && f.next_page() > 0) else { return };
        let Ok(next) = DirectoryQuery::new(query.text(), query.country_code(), query.billing_invoices_only(), found.pages as i64) else { return };
        found.is_loading = true;
        found.problem = None;
        self.ask_page_as(number, next, environment);
    }

    fn ask_page(&self, query: DirectoryQuery, environment: Environment) {
        self.ask_page_as(self.numbers, query, environment);
    }
    fn ask_page_as(&self, number: u64, query: DirectoryQuery, environment: Environment) {
        let failed = move |why: String| DirectorySearchResult::failed(environment, SystemTime::now(), &why);
        self.ask(number, environment, move |network| network.search(&query, environment), failed, What::Page);
    }

    /// One thread for each question: they wait for different servers. `failed` makes the answer when there
    /// is none, so that nothing is waited for without end.
    fn ask<T: 'static>(
        &self,
        number: u64,
        environment: Environment,
        call: impl FnOnce(&dyn Network) -> T + Send + 'static,
        failed: impl Fn(String) -> T + Copy + Send + 'static,
        what: fn(T) -> What,
    ) {
        let (network, deliver) = (self.network.clone(), self.deliver.clone());
        let answer = move |result| Answer { number, environment, what: what(result) };
        let began = std::thread::Builder::new()
            .name("peppol".into())
            .spawn(move || deliver(answer(guarded(|| call(&*network)).unwrap_or_else(|why| failed(why.to_string())))));
        if let Err(why) = began {
            (self.deliver)(answer(failed(why.to_string())));
        }
    }

    /// Back from a lookup to the results it was opened from. They are not asked for again.
    pub fn back(&mut self) {
        self.is_search_shown = self.search.is_some();
    }

    /// Takes an answer. It changes nothing when something else was asked since.
    pub fn accept(&mut self, answer: Answer) -> Arrival {
        let Answer { number, environment, what } = answer;
        let at = environment as usize;
        match what {
            What::Lookup(result) => {
                let Some(lookup) = self.lookup.as_mut().filter(|l| l.number == number) else { return Arrival::Quiet };
                lookup.answers[at] = Some(result);
                if lookup.is_running() || self.is_search_shown { Arrival::Quiet } else { Arrival::LookedUp }
            }
            What::Page(page) => {
                let Some(search) = self.search.as_mut().filter(|s| s.number == number) else { return Arrival::Quiet };
                let Some(found) = &mut search.found[at] else {
                    search.found[at] = Some(Found::new(page));
                    if search.is_running() {
                        return Arrival::Quiet;
                    }
                    let count = |e: Environment| search.found(e).map_or(0, |f| f.last.total_count);
                    if search.environment == Environment::Production && count(Environment::Production) == 0 && count(Environment::Test) > 0 {
                        search.environment = Environment::Test;
                    }
                    return if self.is_search_shown { Arrival::Searched } else { Arrival::Quiet };
                };
                found.is_loading = false;
                if page.status == DirectoryStatus::Found {
                    let mut next = Found::new(page);
                    if next.matches.is_empty() {
                        // It has fewer than it counted: that was all.
                        next.last.total_count = next.last.total_count.min(found.matches.len());
                    } else {
                        found.pages += 1;
                    }
                    found.matches.append(&mut next.matches);
                    found.last = next.last;
                } else {
                    found.problem = Some(page);
                }
                if self.is_search_shown { Arrival::More(environment) } else { Arrival::Quiet }
            }
        }
    }
}

/// Whether the text is looked for in the Directory, and not a participant's ID.
pub fn is_search_text(text: &str) -> bool {
    !text.trim().is_empty() && !fakt_core::peppol_directory::looks_like_participant_id(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    /// Answers with what was asked.
    struct Echo;
    impl Network for Echo {
        fn look_up(&self, participant: &ParticipantId, environment: Environment) -> LookupResult {
            assert!(participant.value != "0000000000", "a fault in the library");
            LookupResult {
                environment,
                status: if environment == Environment::Test { Status::Registered } else { Status::NotRegistered },
                billing_capability: BillingCapability::Unknown,
                checked_at: SystemTime::now(),
                message: participant.value.clone(),
                discovery_details: Default::default(),
            }
        }
        fn search(&self, query: &DirectoryQuery, environment: Environment) -> DirectorySearchResult {
            let mut result = DirectorySearchResult::failed(environment, SystemTime::now(), "");
            if query.text() == "wait" && query.page_index() > 0 {
                return DirectorySearchResult::rate_limited(environment, SystemTime::now(), 30);
            }
            result.status = DirectoryStatus::Found;
            // 50 in Test, none in Production; the last page is short of what was counted.
            if environment == Environment::Test {
                result.total_count = 50;
                let left = [20, 20, 0][query.page_index()];
                result.matches = (0..left)
                    .map(|i| DirectoryMatch {
                        participant_id: format!("0208:{}", query.page_index() * 20 + i),
                        document_types: vec![],
                        document_type_count: 0,
                        lists_billing_invoice: false,
                        entities: vec![],
                    })
                    .collect();
            }
            result
        }
    }

    fn lookups() -> (Lookups, Receiver<Answer>) {
        let (send, receive) = channel();
        (Lookups::new(Echo, move |a| drop(send.send(a))), receive)
    }

    #[test]
    fn an_answer_counts_only_for_the_last_question() {
        let (mut l, answers) = lookups();
        assert!(matches!(l.look_up("no id", false), Err(Refusal::Text(_))));
        assert!(l.lookup().is_none());
        l.look_up("0208:0105477107", false).unwrap();
        assert_eq!(l.look_up("0208:0105477108", false), Err(Refusal::Busy));
        assert_eq!(l.accept(answers.recv().unwrap()), Arrival::Quiet);
        let late = answers.recv().unwrap();
        // A search comes over it, and the answer does not take the screen back.
        l.search("Acme", "", false).unwrap();
        assert_eq!(l.accept(late), Arrival::Quiet);
        assert!(l.lookup().is_none() && l.search_shown().is_some());
        l.accept(answers.recv().unwrap());
        assert_eq!(l.accept(answers.recv().unwrap()), Arrival::Searched);
        assert_eq!(l.search_shown().unwrap().environment, Environment::Test, "only that one has any");

        // Two lookups one after the other: the first one's answer is not the second one's.
        l.look_up("0208:1", true).unwrap();
        assert!(l.lookup().unwrap().is_from_search);
        assert_eq!(l.lookup().unwrap().environment, Environment::Test);
        let (a, b) = (answers.recv().unwrap(), answers.recv().unwrap());
        let old = Answer {
            number: a.number - 1,
            environment: a.environment,
            what: What::Lookup(Echo.look_up(&parse_participant_id("0208:9").unwrap(), a.environment)),
        };
        assert_eq!(l.accept(old), Arrival::Quiet);
        assert!(l.lookup().unwrap().is_running());
        l.accept(a);
        assert_eq!(l.accept(b), Arrival::LookedUp);
        assert_eq!(l.lookup().unwrap().answer(Environment::Test).unwrap().message, "1");
        assert!(l.lookup().unwrap().checked_at().is_some());
        l.back();
        assert_eq!(l.search_shown().unwrap().query.text(), "Acme");
    }

    #[test]
    fn a_fault_ends_as_a_failed_lookup() {
        let (mut l, answers) = lookups();
        l.look_up("0208:0000000000", false).unwrap();
        l.accept(answers.recv().unwrap());
        assert_eq!(l.accept(answers.recv().unwrap()), Arrival::LookedUp);
        assert_eq!(l.lookup().unwrap().answer(Environment::Production).unwrap().status, Status::LookupFailed);
        assert!(!l.is_looking_up());
    }

    #[test]
    fn pages_follow_each_other_until_the_directory_has_no_more() {
        let (mut l, answers) = lookups();
        l.search("many", "", false).unwrap();
        l.accept(answers.recv().unwrap());
        l.accept(answers.recv().unwrap());
        let found = |l: &Lookups| l.search_shown().and_then(|s| s.found(s.environment).map(|f| (f.matches.len(), f.next_page(), f.last.total_count))).unwrap();
        assert_eq!(found(&l), (20, 20, 50));
        l.more();
        l.more();
        assert_eq!(l.accept(answers.recv().unwrap()), Arrival::More(Environment::Test));
        assert_eq!(found(&l), (40, 10, 50));
        assert!(answers.try_recv().is_err(), "it was asked once");
        l.more();
        l.accept(answers.recv().unwrap());
        assert_eq!(found(&l), (40, 0, 40));

        l.search("wait", "", false).unwrap();
        l.accept(answers.recv().unwrap());
        l.accept(answers.recv().unwrap());
        l.more();
        l.accept(answers.recv().unwrap());
        let search = l.search_shown().unwrap();
        let f = search.found(Environment::Test).unwrap();
        assert_eq!((f.matches.len(), f.problem.as_ref().unwrap().status), (20, DirectoryStatus::RateLimited));
        assert_eq!(f.next_page(), 20, "it can be asked for again");
    }

    #[test]
    fn tells_an_id_from_a_name() {
        // A letter of two bytes wherever the prefix may end.
        for n in 0..24 {
            assert!(is_search_text(&format!("{}é", "1".repeat(n))), "{n}");
        }
        assert!(is_search_text("Acme") && is_search_text("FR123456789"));
        assert!(!is_search_text("  ") && !is_search_text("0208:0105477107"));
    }
}
