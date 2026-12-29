use super::*;

impl Container {
    /// Removes what sbx keeps from making the sandbox `name` that nothing needs anymore: copies
    /// of the snapshot it started from, or the base image that a newer one replaced.
    pub(super) fn tidy_after_create(&self, name: &str) -> Result<()> {
        match &self.template {
            Some(template) => self.remove_sbx_copies(template),
            None => self.replace_base(name, &crate::data_dir().join("sbx-base")),
        }
    }

    /// Existing sandboxes don't need the copies, and new ones start as fast without them.
    pub(super) fn remove_sbx_copies(&self, tag: &str) -> Result<()> {
        let listed = self.sbx_templates()?;
        let tag = short_image_name(tag);
        let template = listed.iter().find(|t| short_image_name(&t.name) == tag);
        match template.and_then(|t| t.id.as_deref()) {
            Some(id) => self.remove_copies_of(id, &listed),
            None => Ok(()),
        }
    }

    /// `last` holds the base worki used last. sbx doesn't list bases, so one that isn't removed
    /// here stays on disk for good.
    fn replace_base(&self, name: &str, last: &Path) -> Result<()> {
        let inspected = self.checked(["inspect", "--json", name], "inspecting the sandbox")?;
        let Some(base) = parse_sbx_base(&inspected) else {
            return Ok(());
        };
        let old = std::fs::read_to_string(last).unwrap_or_default();
        if old == base {
            return Ok(());
        }
        if let Some((_, digest)) = old.split_once("@sha256:") {
            self.remove_copies_of(digest, &self.sbx_templates()?)?;
            self.remove_sbx_image(&old).ok();
        }
        std::fs::write(last, base)?;
        Ok(())
    }

    fn sbx_templates(&self) -> Result<Vec<Template>> {
        let listed = self.checked(["template", "ls", "--json"], "listing templates")?;
        Ok(parse_template_listing(&listed))
    }

    fn remove_copies_of(&self, id: &str, listed: &[Template]) -> Result<()> {
        sbx_cached_copies(listed, id)
            .iter()
            .try_for_each(|copy| self.remove_sbx_image(copy))
    }

    fn remove_sbx_image(&self, image: &str) -> Result<()> {
        let args = ["template", "rm", "--force", image];
        self.checked(args, &format!("removing the cached {image}"))
            .map(drop)
    }
}
