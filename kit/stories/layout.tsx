import { BellIcon, FolderIcon, HomeIcon } from "lucide-react"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { Block, Page } from "@/components/sluurp/auto-layout"
import { Center, Cluster, Grid, Reel, Stack, Switcher, WithSidebar } from "@/components/sluurp/flow"
import { GridList, Navbar, SidebarLayout, StackedLayout } from "@/components/sluurp/layouts"

const Box = ({ children, className = "" }: { children: React.ReactNode; className?: string }) => <div className={`rounded-lg border bg-muted/40 p-4 text-sm ${className}`}>{children}</div>
const LINKS = [
  { label: "Home", href: "#a", current: true },
  { label: "Projects", href: "#b" },
  { label: "Team", href: "#c" },
  { label: "Billing", href: "#d" },
  { label: "Settings", href: "#e" },
]

export const flow = {
  Grid: () => (
    <Grid min="12rem" divided>
      {Array.from({ length: 7 }, (_, i) => (
        <Box key={i}>Card {i + 1}</Box>
      ))}
    </Grid>
  ),
  Bento: () => (
    <Grid min="10rem">
      <Box className="h-full" data-span={2} data-rows={2}>
        Wide and tall
      </Box>
      {Array.from({ length: 5 }, (_, i) => (
        <Box key={i}>Tile {i + 1}</Box>
      ))}
    </Grid>
  ),
  Cluster: () => (
    <Cluster>
      {["Design", "React", "Bun", "Rust", "SQLite", "Tailwind"].map((t) => (
        <Badge key={t} variant="secondary">
          {t}
        </Badge>
      ))}
    </Cluster>
  ),
  Switcher: () => (
    <Switcher threshold="28rem">
      <Box>One</Box>
      <Box>Two</Box>
      <Box>Three</Box>
    </Switcher>
  ),
  "With sidebar": () => (
    <WithSidebar side={<Box>Filters</Box>}>
      <Box>The content, which pushes the side under it once it would be squeezed.</Box>
    </WithSidebar>
  ),
  Center: () => (
    <Center max="40ch">
      <Stack gap="0.5rem">
        <Box>A comfortable measure, centred.</Box>
        <Box>With a gutter that grows with the window.</Box>
      </Stack>
    </Center>
  ),
  Reel: () => (
    <Reel>
      {Array.from({ length: 8 }, (_, i) => (
        <Box key={i}>Card {i + 1}</Box>
      ))}
    </Reel>
  ),
}

export const autoLayout = {
  Default: () => (
    <Page>
      <Block role="main" ideal="60ch">
        <Card>
          <CardHeader>
            <CardTitle>The lesson</CardTitle>
          </CardHeader>
          <CardContent className="text-sm text-muted-foreground">The main block takes the room that is left, its text kept to a comfortable measure.</CardContent>
        </Card>
      </Block>
      <Block role="aside" title="Glossary">
        <Box>Glossary</Box>
      </Block>
      <Block role="aside" title="Related" fold priority={4}>
        <Box>Related, folded where there is no room beside the others.</Box>
      </Block>
    </Page>
  ),
}

export const layouts = {
  Stacked: () => (
    <div className="overflow-hidden rounded-xl border">
      <StackedLayout
        navbar={<Navbar brand="Harbor" links={LINKS} end={<Button variant="ghost" size="icon-sm" aria-label="Notifications"><BellIcon /></Button>} />}
        header={<h1 className="text-xl font-semibold">Projects</h1>}
      >
        <GridList
          items={[
            { title: "Website", subtitle: "Marketing", mark: <FolderIcon />, meta: <Badge>Live</Badge>, href: "#" },
            { title: "Mobile app", subtitle: "Product", mark: "MA", meta: "3 days ago" },
            { title: "Docs", subtitle: "Product", mark: <FolderIcon /> },
          ]}
        />
      </StackedLayout>
    </div>
  ),
  Sidebar: () => (
    <div className="h-80 overflow-hidden rounded-xl border">
      <SidebarLayout
        brand="Harbor"
        sidebar={
          <nav className="grid gap-1 p-3 text-sm">
            {LINKS.map((l) => (
              <a key={l.href} href={l.href} className="flex items-center gap-2 rounded-md px-2 py-1.5 hover:bg-muted">
                <HomeIcon className="size-4" />
                {l.label}
              </a>
            ))}
          </nav>
        }
      >
        <Box>The page, beside the sidebar where there is room.</Box>
      </SidebarLayout>
    </div>
  ),
}
