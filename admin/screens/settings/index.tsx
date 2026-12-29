/** Sluurp's own settings: the apps it answers for, storage, limits, connections, and the projects. */
import { Page } from "../parts"
import { AppsSection } from "./apps"
import { StorageSection } from "./storage"
import { RateLimitsSection } from "./rate-limits"
import { AdminAddressesSection } from "./admin-addresses"
import { ConnectionsSection } from "./connections"
import { OutboundSections } from "./outbound"
import { ExportSection, ProjectsSection } from "./projects"

export function SettingsScreen() {
  return (
    <Page>
      <AppsSection />
      <StorageSection />
      <RateLimitsSection />
      <AdminAddressesSection />
      <ConnectionsSection />
      <OutboundSections />
      <ExportSection />
      <ProjectsSection />
    </Page>
  )
}
