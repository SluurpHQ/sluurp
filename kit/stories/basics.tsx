import { BellIcon, CheckIcon, UserPlusIcon } from "lucide-react"
import { Avatar, AvatarFallback } from "@/components/ui/avatar"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Changelog, Version } from "@/components/sluurp/changelog"
import { DescriptionList } from "@/components/sluurp/description-list"
import { Fact } from "@/components/sluurp/fact"
import { Feed } from "@/components/sluurp/feed"
import { Heading, Subheading } from "@/components/sluurp/heading"
import { LinkCard } from "@/components/sluurp/link-card"
import { SettingsFrame, SettingsSection } from "@/components/sluurp/settings"
import { StackedList } from "@/components/sluurp/stacked-list"
import { Stat, StatGroup } from "@/components/sluurp/stat"
import { Steps } from "@/components/sluurp/steps"
import { Code, Strong, Text, TextLink } from "@/components/sluurp/text"

const person = (initials: string) => (
  <Avatar className="size-8">
    <AvatarFallback>{initials}</AvatarFallback>
  </Avatar>
)

export const descriptionList = {
  Default: () => (
    <DescriptionList
      items={[
        { term: "Customer", details: "Michael Foster" },
        { term: "Event", details: "Bear Hug: Live in Concert" },
        { term: "Amount", details: "$150.00 USD" },
        { term: "Card", details: "•••• 4242" },
      ]}
    />
  ),
}

export const fact = {
  Default: () => (
    <div className="grid max-w-sm grid-cols-3 gap-4">
      <Fact label="Plan">Business</Fact>
      <Fact label="Seats">12</Fact>
      <Fact label="Renews">March 3, 2027, a long date cut short</Fact>
    </div>
  ),
}

export const feed = {
  Default: () => (
    <Feed
      className="max-w-md"
      items={[
        { who: "Ana", what: "created the project", when: "3d", icon: person("A") },
        { who: "Bo", what: "invited Cy", when: "2d", icon: <UserPlusIcon /> },
        { who: "Cy", what: "commented", when: "5h", note: "Looks good to me, ship it." },
        { what: "The build passed", when: "1h", icon: <CheckIcon /> },
      ]}
    />
  ),
}

export const heading = {
  Default: () => (
    <div className="grid gap-2">
      <Heading>Settings</Heading>
      <Subheading>Notifications</Subheading>
    </div>
  ),
}

export const linkCard = {
  Default: () => <LinkCard className="max-w-md" href="https://bun.sh/docs" title="Bun docs" description="Bun is a fast all-in-one JavaScript runtime." />,
}

export const settings = {
  Default: () => (
    <SettingsFrame className="max-w-xl">
      <SettingsSection title="Notifications" about="What we send you, and where.">
        <Text>Email on every comment.</Text>
      </SettingsSection>
      <SettingsSection title="Danger zone">
        <Button variant="destructive" className="w-fit">
          Delete account
        </Button>
      </SettingsSection>
    </SettingsFrame>
  ),
}

export const stackedList = {
  Default: () => (
    <StackedList
      className="max-w-md"
      items={[
        { title: "Leslie Alexander", subtitle: "leslie@example.com", leading: person("LA"), meta: <Badge>Owner</Badge> },
        { title: "Michael Foster", subtitle: "michael@example.com", leading: person("MF"), meta: "Member", href: "#" },
        { title: "Dries Vincent", subtitle: "dries@example.com", leading: person("DV"), meta: <BellIcon className="size-4" /> },
      ]}
    />
  ),
}

export const stat = {
  Default: () => (
    <StatGroup>
      <Stat label="Revenue" value="$405,091" change="+4.75%" since="from last month" />
      <Stat label="Overdue" value="$12,787" change="-1.4%" since="from last month" />
      <Stat label="Accounts" value="1,204" change="0" />
    </StatGroup>
  ),
}

export const steps = {
  Default: () => (
    <Steps
      steps={[
        { name: "Account", description: "Who you are", status: "done", href: "#" },
        { name: "Profile", description: "What you do", status: "current" },
        { name: "Done", description: "All set" },
      ]}
    />
  ),
  Vertical: () => <Steps orientation="vertical" steps={[{ name: "One", status: "done" }, { name: "Two", status: "current" }, { name: "Three" }]} />,
}

export const text = {
  Default: () => (
    <Text className="max-w-prose">
      Read the <TextLink href="#">guide</TextLink>, then run <Code>bun install</Code>. <Strong>It takes a second.</Strong>
    </Text>
  ),
}

const LOG = {
  version: "0.4.0",
  entries: [
    { version: null, date: "", sections: [{ title: "", items: ["Charts on **shadcn**."] }] },
    { version: "0.4.0", date: "2026-10-06", sections: [{ title: "Added", items: ["The kit on React and `shadcn`.", "See [the docs](/docs)."] }, { title: "Fixed", items: ["Menus at 14px."] }] },
  ],
}

export const changelog = {
  Default: () => <Changelog data={LOG} />,
  Released: () => <Changelog data={LOG} released />,
  Version: () => <Version data={LOG} href="#Changelog" />,
}
