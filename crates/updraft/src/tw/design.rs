//! Tailwind's design system (`design-system.ts`): the theme, utilities and variants, and what was parsed so far.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexMap;

use super::candidate::{Candidate, Variant, parse_candidate, parse_variant};
use super::theme::{self, Theme};
use super::utilities::{Utilities, create_utilities, with_alpha};
use super::utils::extract_used_variables;
use super::variants::{Variants, create_variants};

pub struct DesignSystem {
    pub theme: Theme,
    pub utilities: Utilities,
    pub variants: Variants,
    pub invalid_candidates: RefCell<HashSet<String>>,
    pub important: bool,
    /// Every variant parsed, in the order first seen: their sort order is worked out over all of them.
    pub parsed_variants: RefCell<IndexMap<String, Option<Rc<Variant>>>>,
    parsed_candidates: RefCell<HashMap<String, Rc<Vec<Candidate>>>>,
    tracked: RefCell<HashSet<String>>,
    /// The resolved v3 config theme, made the first time a dot path (`theme(colors.red.500)`) is read.
    compat: RefCell<Option<Rc<super::js::J>>>,
}

impl DesignSystem {
    pub fn new(theme: Theme) -> DesignSystem {
        let utilities = create_utilities(&theme);
        let variants = create_variants(&theme);
        DesignSystem {
            theme,
            utilities,
            variants,
            invalid_candidates: RefCell::new(HashSet::new()),
            important: false,
            parsed_variants: RefCell::new(IndexMap::new()),
            parsed_candidates: RefCell::new(HashMap::new()),
            tracked: RefCell::new(HashSet::new()),
            compat: RefCell::new(None),
        }
    }

    pub fn parse_variant(&self, variant: &str) -> Option<Rc<Variant>> {
        if let Some(v) = self.parsed_variants.borrow().get(variant) {
            return v.clone();
        }
        let parsed = parse_variant(variant, self).map(Rc::new);
        self.parsed_variants
            .borrow_mut()
            .insert(variant.to_string(), parsed.clone());
        parsed
    }

    pub fn parse_candidate(&self, candidate: &str) -> Rc<Vec<Candidate>> {
        if let Some(c) = self.parsed_candidates.borrow().get(candidate) {
            return c.clone();
        }
        let parsed = Rc::new(parse_candidate(candidate, self));
        self.parsed_candidates
            .borrow_mut()
            .insert(candidate.to_string(), parsed.clone());
        parsed
    }

    /// Returns each parsed variant's place in the sort; equal ones share one.
    pub fn variant_order(&self) -> HashMap<*const Variant, u32> {
        let mut all: Vec<Rc<Variant>> = self
            .parsed_variants
            .borrow()
            .values()
            .flatten()
            .cloned()
            .collect();
        all.sort_by(|a, z| self.variants.compare(Some(a), Some(z), &self.theme).cmp(&0));
        let mut order = HashMap::new();
        let mut prev: Option<Rc<Variant>> = None;
        let mut index = 0;
        for v in all {
            if let Some(p) = &prev
                && self.variants.compare(Some(p), Some(&v), &self.theme) != 0
            {
                index += 1;
            }
            order.insert(Rc::as_ptr(&v), index);
            prev = Some(v);
        }
        order
    }

    /// Resolves a theme value such as `--color-red-500 / 50%`, with the opacity applied.
    pub fn resolve_theme_value(&self, path: &str, force_inline: bool) -> Option<String> {
        let (path, modifier) = match path.rfind('/') {
            Some(i) => (path[..i].trim(), Some(path[i + 1..].trim())),
            None => (path, None),
        };
        let value = self.theme.resolve(
            None,
            &[path],
            if force_inline {
                theme::INLINE
            } else {
                theme::NONE
            },
        )?;
        match modifier {
            Some(m) if !m.is_empty() => Some(with_alpha(&value, m)),
            _ => Some(value),
        }
    }

    pub fn compat_theme(&self, make: impl FnOnce() -> super::js::J) -> Rc<super::js::J> {
        if let Some(t) = self.compat.borrow().as_ref() {
            return t.clone();
        }
        let t = Rc::new(make());
        *self.compat.borrow_mut() = Some(t.clone());
        t
    }

    pub fn set_compat_theme(&self, theme: super::js::J) {
        *self.compat.borrow_mut() = Some(Rc::new(theme));
    }

    pub fn track_used_variables(&self, raw: &str) {
        if !self.tracked.borrow_mut().insert(raw.to_string()) {
            return;
        }
        for v in extract_used_variables(raw) {
            self.theme.mark_used_variable(&v);
        }
    }
}
