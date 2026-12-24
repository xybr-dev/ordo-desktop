//! The Mass template library of one Parish and the rules that span templates.

use std::collections::BTreeMap;
use std::fmt;

use crate::identity::{EntityId, MassItemId, MassSectionId, MassTemplateId, RevisionId};
use crate::mass_planning::templates::{
    CelebrationContext, MassTemplate, MassTemplateDraft, Ranking, TemplateDetails, TemplateItem,
    rank,
};
use crate::mass_sections::{MassSections, SectionError};
use crate::song_library::{Language, canonical, match_key};

/// The Mass templates of one Parish.
///
/// Names are unique ignoring case and spacing. A language has at most one
/// fallback, and only an active template can be it. A section or item identity
/// belongs to one template. Every operation either succeeds or leaves the
/// library unchanged.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MassTemplates {
    templates: BTreeMap<MassTemplateId, MassTemplate>,
    /// Every section identity and the template that first used it. An entry is
    /// never removed, because earlier revisions may still name it.
    section_ids: BTreeMap<MassSectionId, MassTemplateId>,
    /// Item identities, with the same rules as `section_ids`.
    item_ids: BTreeMap<MassItemId, MassTemplateId>,
}

impl MassTemplates {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every template, archived ones included, in identity order.
    pub fn templates(&self) -> impl Iterator<Item = &MassTemplate> {
        self.templates.values()
    }

    /// One template.
    pub fn template(&self, id: MassTemplateId) -> Result<&MassTemplate, MassTemplateError> {
        self.templates
            .get(&id)
            .ok_or(MassTemplateError::UnknownTemplate(id))
    }

    /// Rebuilds a library from stored templates, all or nothing, checking
    /// every rule `create` and the edits enforce. A language may have active
    /// templates and no fallback.
    ///
    /// `reserved` restores the identities earlier revisions used. An entry may
    /// name a template that is not in `templates`, so that a damaged one keeps
    /// its identities.
    pub fn hydrate(
        templates: Vec<HydrateTemplate>,
        reserved: Vec<HydrateReserved>,
    ) -> Result<Self, HydrationError> {
        let mut library = Self::new();
        for stored in reserved {
            library.reserve_stored(&stored)?;
        }
        for stored in templates {
            let template = stored.id;
            let breach = |cause| HydrationError { template, cause };
            if stored.fallback && stored.archived {
                return Err(breach(MassTemplateError::ArchivedFallback));
            }
            library
                .insert(stored.id, stored.revision, stored.draft)
                .map_err(breach)?;
            let language = library.template(template).map_err(breach)?.language;
            let taken = library
                .templates
                .values()
                .any(|other| other.fallback && other.language == language);
            if stored.fallback && taken {
                return Err(breach(MassTemplateError::SecondFallback));
            }
            let built = library.template_mut(template).map_err(breach)?;
            built.fallback = stored.fallback;
            built.archived = stored.archived;
        }
        Ok(library)
    }

    /// Creates a template. The first one in a language becomes its fallback.
    pub fn create(
        &mut self,
        id: MassTemplateId,
        revision: RevisionId,
        draft: MassTemplateDraft,
    ) -> Result<&MassTemplate, MassTemplateError> {
        let first = canonical(&draft.language)
            .map(Language::name)
            .is_some_and(|language| {
                !self
                    .templates
                    .values()
                    .any(|template| template.language == language)
            });
        self.insert(id, revision, draft)?;
        self.template_mut(id)?.fallback = first;
        self.template(id)
    }

    /// Creates a template with the source's description and structure under
    /// new identities from `new_id`. The source may be archived.
    pub fn duplicate(
        &mut self,
        source: MassTemplateId,
        id: MassTemplateId,
        revision: RevisionId,
        name: &str,
        language: &str,
        new_id: impl FnMut() -> EntityId,
    ) -> Result<&MassTemplate, MassTemplateError> {
        let source = self.template(source)?;
        let sections = source
            .sections
            .copy_with(new_id, |item, id| item.with_id(id))
            .map_err(MassTemplateError::DuplicateIdentity)?;
        let mut draft = MassTemplateDraft::new(name, language, sections);
        draft.details = source.details.clone();
        self.create(id, revision, draft)
    }

    /// Adds an active template that is no fallback, after every check.
    fn insert(
        &mut self,
        id: MassTemplateId,
        revision: RevisionId,
        draft: MassTemplateDraft,
    ) -> Result<(), MassTemplateError> {
        if self.templates.contains_key(&id) {
            return Err(MassTemplateError::DuplicateTemplate(id));
        }
        self.check_name(&draft.name, None)?;
        let Some(language) = canonical(&draft.language).map(Language::name) else {
            return Err(MassTemplateError::UnlistedLanguage(draft.language));
        };
        check_details(&draft.details)?;
        self.check_identities(id, &draft.sections)?;
        self.reserve_identities(id, &draft.sections);
        self.templates.insert(
            id,
            MassTemplate {
                id,
                name: draft.name,
                language,
                details: draft.details,
                sections: draft.sections,
                revision,
                fallback: false,
                archived: false,
            },
        );
        Ok(())
    }

    /// Reserves one stored template's used identities, refusing any another
    /// template holds.
    fn reserve_stored(&mut self, stored: &HydrateReserved) -> Result<(), HydrationError> {
        let owner = stored.template;
        let breach = |error| HydrationError {
            template: owner,
            cause: MassTemplateError::Section(error),
        };
        for section in &stored.sections {
            if *self.section_ids.entry(*section).or_insert(owner) != owner {
                return Err(breach(SectionError::DuplicateSection(*section)));
            }
        }
        for item in &stored.items {
            if *self.item_ids.entry(*item).or_insert(owner) != owner {
                return Err(breach(SectionError::DuplicateItem(*item)));
            }
        }
        Ok(())
    }

    /// Renames a template as a new revision.
    pub fn rename(
        &mut self,
        id: MassTemplateId,
        revision: RevisionId,
        name: &str,
    ) -> Result<(), MassTemplateError> {
        self.check_edit(id, revision)?;
        self.check_name(name, Some(id))?;
        let template = self.active_mut(id)?;
        template.name = name.to_owned();
        template.revision = revision;
        Ok(())
    }

    /// Replaces the description as a new revision.
    pub fn edit_details(
        &mut self,
        id: MassTemplateId,
        revision: RevisionId,
        details: TemplateDetails,
    ) -> Result<(), MassTemplateError> {
        self.check_edit(id, revision)?;
        check_details(&details)?;
        let template = self.active_mut(id)?;
        template.details = details;
        template.revision = revision;
        Ok(())
    }

    /// Changes sections and items as one new revision. When `edit` fails, none
    /// of its changes are kept.
    pub fn edit_sections(
        &mut self,
        id: MassTemplateId,
        revision: RevisionId,
        edit: impl FnOnce(&mut MassSections<TemplateItem>) -> Result<(), SectionError>,
    ) -> Result<(), MassTemplateError> {
        let mut sections = self.check_edit(id, revision)?.sections.clone();
        edit(&mut sections).map_err(MassTemplateError::Section)?;
        self.check_identities(id, &sections)?;
        self.reserve_identities(id, &sections);
        let template = self.active_mut(id)?;
        template.sections = sections;
        template.revision = revision;
        Ok(())
    }

    /// Makes a template its language's fallback and returns the one that lost
    /// the role.
    pub fn choose_fallback(
        &mut self,
        id: MassTemplateId,
    ) -> Result<Option<MassTemplateId>, MassTemplateError> {
        let language = self.active_mut(id)?.language;
        let previous = self
            .templates
            .values_mut()
            .find(|other| other.fallback && other.language == language && other.id != id)
            .map(|other| {
                other.fallback = false;
                other.id
            });
        self.active_mut(id)?.fallback = true;
        Ok(previous)
    }

    /// Hides a template from recommendation. Archiving the fallback leaves its
    /// language without one.
    pub fn archive(&mut self, id: MassTemplateId) -> Result<(), MassTemplateError> {
        let template = self.template_mut(id)?;
        if template.archived {
            return Err(MassTemplateError::AlreadyArchived(id));
        }
        template.archived = true;
        template.fallback = false;
        Ok(())
    }

    /// Brings an archived template back, without any fallback role.
    pub fn restore(&mut self, id: MassTemplateId) -> Result<(), MassTemplateError> {
        let template = self.template_mut(id)?;
        if !template.archived {
            return Err(MassTemplateError::NotArchived(id));
        }
        template.archived = false;
        Ok(())
    }

    /// Ranks the active templates of `language` for a Celebration.
    pub fn rank(&self, language: &str, context: CelebrationContext) -> Ranking {
        let language = canonical(language).map(Language::name);
        let candidates = self
            .templates
            .values()
            .filter(|template| !template.archived && Some(template.language) == language);
        rank(candidates, context)
    }

    fn template_mut(&mut self, id: MassTemplateId) -> Result<&mut MassTemplate, MassTemplateError> {
        self.templates
            .get_mut(&id)
            .ok_or(MassTemplateError::UnknownTemplate(id))
    }

    fn active_mut(&mut self, id: MassTemplateId) -> Result<&mut MassTemplate, MassTemplateError> {
        let template = self.template_mut(id)?;
        if template.archived {
            return Err(MassTemplateError::Archived(id));
        }
        Ok(template)
    }

    /// The template, when it may be edited as `revision`.
    fn check_edit(
        &self,
        id: MassTemplateId,
        revision: RevisionId,
    ) -> Result<&MassTemplate, MassTemplateError> {
        let template = self.template(id)?;
        if template.archived {
            return Err(MassTemplateError::Archived(id));
        }
        if template.revision == revision {
            return Err(MassTemplateError::RevisionUnchanged);
        }
        Ok(template)
    }

    /// Refuses a section or item identity that another template has used.
    fn check_identities(
        &self,
        own: MassTemplateId,
        sections: &MassSections<TemplateItem>,
    ) -> Result<(), MassTemplateError> {
        let other = |holder: Option<&MassTemplateId>| holder.is_some_and(|holder| *holder != own);
        for section in sections.sections() {
            if other(self.section_ids.get(&section.id())) {
                let error = SectionError::DuplicateSection(section.id());
                return Err(MassTemplateError::Section(error));
            }
            for item in section.items() {
                if other(self.item_ids.get(&item.id())) {
                    let error = SectionError::DuplicateItem(item.id());
                    return Err(MassTemplateError::Section(error));
                }
            }
        }
        Ok(())
    }

    fn reserve_identities(&mut self, own: MassTemplateId, sections: &MassSections<TemplateItem>) {
        for section in sections.sections() {
            self.section_ids.insert(section.id(), own);
            self.item_ids
                .extend(section.items().iter().map(|item| (item.id(), own)));
        }
    }

    fn check_name(&self, name: &str, own: Option<MassTemplateId>) -> Result<(), MassTemplateError> {
        let key = match_key(name);
        if key.is_empty() {
            return Err(MassTemplateError::BlankName);
        }
        let taken = self
            .templates
            .values()
            .any(|other| Some(other.id) != own && match_key(&other.name) == key);
        if taken {
            return Err(MassTemplateError::DuplicateName);
        }
        Ok(())
    }
}

fn check_details(details: &TemplateDetails) -> Result<(), MassTemplateError> {
    let texts = [
        (TemplateField::Purpose, &details.purpose),
        (TemplateField::ResponseHeader, &details.response_header),
        (TemplateField::PsalmHeader, &details.psalm_header),
    ];
    for (field, text) in texts {
        if text.as_ref().is_some_and(|text| text.trim().is_empty()) {
            return Err(MassTemplateError::BlankField(field));
        }
    }
    Ok(())
}

/// One stored template to rebuild.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydrateTemplate {
    /// The stored identity.
    pub id: MassTemplateId,
    /// The stored content and language.
    pub draft: MassTemplateDraft,
    /// The revision that saved the content.
    pub revision: RevisionId,
    /// Whether it is its language's fallback.
    pub fallback: bool,
    /// Whether it is archived.
    pub archived: bool,
}

impl From<&MassTemplate> for HydrateTemplate {
    fn from(template: &MassTemplate) -> Self {
        let mut draft = MassTemplateDraft::new(
            template.name.clone(),
            template.language,
            template.sections.clone(),
        );
        draft.details = template.details.clone();
        Self {
            id: template.id,
            draft,
            revision: template.revision,
            fallback: template.fallback,
            archived: template.archived,
        }
    }
}

/// The section and item identities one template has ever used, dropped ones
/// included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydrateReserved {
    /// The template that owns them.
    pub template: MassTemplateId,
    /// Every section identity it has used.
    pub sections: Vec<MassSectionId>,
    /// Every item identity it has used.
    pub items: Vec<MassItemId>,
}

/// A stored template that breaks a library rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydrationError {
    /// The template at fault.
    pub template: MassTemplateId,
    /// The rule it breaks.
    pub cause: MassTemplateError,
}

impl fmt::Display for HydrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "stored Mass template {} is invalid: {}",
            self.template, self.cause
        )
    }
}

impl std::error::Error for HydrationError {}

/// An optional template text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateField {
    /// The purpose.
    Purpose,
    /// The default Response header.
    ResponseHeader,
    /// The default Responsorial Psalm header.
    PsalmHeader,
}

impl fmt::Display for TemplateField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Purpose => "purpose",
            Self::ResponseHeader => "Response header",
            Self::PsalmHeader => "Psalm header",
        })
    }
}

/// Why a template library operation was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MassTemplateError {
    /// No template has this identity.
    UnknownTemplate(MassTemplateId),
    /// A template already has this identity.
    DuplicateTemplate(MassTemplateId),
    /// The name is blank.
    BlankName,
    /// Another template has this name, ignoring case and spacing.
    DuplicateName,
    /// An optional text is present but blank.
    BlankField(TemplateField),
    /// The language is not in Ordo's list. Carries the value as given.
    UnlistedLanguage(String),
    /// An edit names the current revision.
    RevisionUnchanged,
    /// The template is archived and read-only until restored.
    Archived(MassTemplateId),
    /// The template is archived already.
    AlreadyArchived(MassTemplateId),
    /// The template is active, so there is nothing to restore.
    NotArchived(MassTemplateId),
    /// A section or item change was refused.
    Section(SectionError),
    /// A duplicate was offered an identity already in use.
    DuplicateIdentity(EntityId),
    /// Another template is this language's fallback already.
    SecondFallback,
    /// An archived template cannot be a fallback.
    ArchivedFallback,
}

impl fmt::Display for MassTemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTemplate(id) => write!(f, "no Mass template has identity {id}"),
            Self::DuplicateTemplate(id) => {
                write!(f, "a Mass template with identity {id} already exists")
            }
            Self::BlankName => f.write_str("the template name is blank"),
            Self::DuplicateName => f.write_str("another template already has this name"),
            Self::BlankField(field) => write!(f, "the {field} is blank"),
            Self::UnlistedLanguage(language) => {
                write!(f, "{language:?} is not in Ordo's list of languages")
            }
            Self::RevisionUnchanged => f.write_str("the change needs a new revision"),
            Self::Archived(id) => write!(f, "template {id} is archived and read-only"),
            Self::AlreadyArchived(id) => write!(f, "template {id} is already archived"),
            Self::NotArchived(id) => write!(f, "template {id} is not archived"),
            Self::Section(error) => error.fmt(f),
            Self::DuplicateIdentity(id) => write!(f, "identity {id} is already in use"),
            Self::SecondFallback => f.write_str("the language already has a fallback template"),
            Self::ArchivedFallback => f.write_str("an archived template cannot be a fallback"),
        }
    }
}

impl std::error::Error for MassTemplateError {}
