//! Which template to recommend for a new Mass plan (Decisions 79 and 286).

use std::cmp::Reverse;

use crate::identity::MassTemplateId;
use crate::mass_planning::templates::model::MassTemplate;
use crate::mass_planning::templates::rules::{CelebrationContext, LiturgicalDay, Season};
use crate::song_library::match_key;

/// Why a template is listed where it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RankReason {
    /// Its days and seasons fit the Celebration.
    Applicable {
        /// The fitting day, when the template names days.
        day: Option<LiturgicalDay>,
        /// The fitting season, when the template names seasons.
        season: Option<Season>,
    },
    /// It is the language's fallback.
    Fallback,
    /// It is only in the right language.
    SameLanguage,
}

/// One ranked template.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RankedTemplate {
    /// The template.
    pub template: MassTemplateId,
    /// Why it is there.
    pub reason: RankReason,
}

/// The active templates of one language, best first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ranking {
    /// Every candidate.
    pub entries: Vec<RankedTemplate>,
    /// The first entry when it is applicable or the fallback.
    pub preselected: Option<MassTemplateId>,
}

/// How specific an applicable template is; greater is more specific. Naming
/// both days and seasons beats naming one; after that, fewer values beat more.
type Specificity = (usize, Reverse<usize>);

/// Ranks templates that are already active and in the wanted language.
pub(in crate::mass_planning) fn rank<'a>(
    templates: impl Iterator<Item = &'a MassTemplate>,
    context: CelebrationContext,
) -> Ranking {
    let mut scored: Vec<_> = templates
        .map(|template| {
            let applicable = applicability(template, context);
            let reason = match applicable {
                Some((reason, _)) => reason,
                None if template.is_fallback() => RankReason::Fallback,
                None => RankReason::SameLanguage,
            };
            // `None` sorts after every `Some` inside `Reverse`, so applicable
            // templates come first, the most specific leading.
            let order = (
                Reverse(applicable.map(|(_, specificity)| specificity)),
                !template.is_fallback(),
                match_key(template.name()),
                template.id(),
            );
            let entry = RankedTemplate {
                template: template.id(),
                reason,
            };
            (order, entry)
        })
        .collect();
    scored.sort_by(|left, right| left.0.cmp(&right.0));
    let entries: Vec<_> = scored.into_iter().map(|(_, entry)| entry).collect();
    let preselected = entries
        .first()
        .filter(|entry| entry.reason != RankReason::SameLanguage)
        .map(|entry| entry.template);
    Ranking {
        entries,
        preselected,
    }
}

/// How a template fits the Celebration. It is applicable when it names days or
/// seasons and every one it names fits.
fn applicability(
    template: &MassTemplate,
    context: CelebrationContext,
) -> Option<(RankReason, Specificity)> {
    let details = template.details();
    let (days, seasons) = (&details.days, &details.seasons);
    if days.is_empty() && seasons.is_empty() {
        return None;
    }
    let day = context.day.filter(|day| days.contains(day));
    let season = context.season.filter(|season| seasons.contains(season));
    if (!days.is_empty() && day.is_none()) || (!seasons.is_empty() && season.is_none()) {
        return None;
    }
    let named = usize::from(!days.is_empty()) + usize::from(!seasons.is_empty());
    let specificity = (named, Reverse(days.len() + seasons.len()));
    Some((RankReason::Applicable { day, season }, specificity))
}
