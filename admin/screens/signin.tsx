/**
 * How people other than this project's own accounts get in: OAuth providers, and directories (LDAP or Active
 * Directory). Both end at an account in a collection, which is why they share a screen.
 */
import * as React from "react"
import { PlusIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Switch } from "@/components/ui/switch"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Textarea } from "@/components/ui/textarea"
import { api, complain, notify } from "../session"
import { ask } from "../shell/ask"
import { EditSheet, Page, Section } from "./parts"
import { tr } from "../i18n"

type Provider = { name: string; collection?: string; client_id?: string; enabled?: boolean; defaults?: Record<string, unknown>; auth_url?: string; token_url?: string; userinfo_url?: string; redirect_uris?: string[] }
type Directory = { name: string; url?: string; collection?: string; provisioning?: string; enabled?: boolean }

const PRESETS = ["google", "github", "microsoft", "gitlab"]
const BLANK_DIRECTORY = {
  name: "corp",
  url: "ldaps://ldap.example.com:636",
  bind_dn: "cn=sluurp,ou=services,dc=example,dc=com",
  bind_password: "",
  user_base: "ou=people,dc=example,dc=com",
  user_filter: "(|(uid={login})(mail={login})(sAMAccountName={login}))",
  attributes: { email: "mail", first_name: "givenName", family_name: "sn" },
  collection: "users",
  provisioning: "mirror",
  defaults: {},
}

const yes = (on?: boolean) => <Badge variant={on ? "secondary" : "outline"}>{on ? tr("On") : tr("Off")}</Badge>

export function SignInScreen() {
  const [providers, setProviders] = React.useState<Provider[]>([])
  const [directories, setDirectories] = React.useState<Directory[]>([])
  const [provider, setProvider] = React.useState<Provider | null | undefined>(undefined)
  const [directory, setDirectory] = React.useState<Directory | null | undefined>(undefined)

  const load = React.useCallback(async () => {
    try {
      const [oauth, ldap] = await Promise.all([api().send("/oauth/providers"), api().send("/directories")])
      setProviders(oauth.items)
      setDirectories(ldap.items)
    } catch (e) {
      complain(e)
    }
  }, [])
  React.useEffect(() => void load(), [load])

  return (
    <Page>
      <Section title={tr("Providers")} description={tr("Google, GitHub, Microsoft and GitLab are presets; anything else needs its three URLs.")}>
        {providers.length ? (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{tr("Provider")}</TableHead>
                <TableHead>{tr("Signs in to")}</TableHead>
                <TableHead className="hidden sm:table-cell">{tr("Client ID")}</TableHead>
                <TableHead>{tr("Enabled")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {providers.map((p) => (
                <TableRow key={p.name} className="cursor-default" onClick={() => setProvider(p)}>
                  <TableCell className="font-medium">{p.name}</TableCell>
                  <TableCell>{p.collection}</TableCell>
                  <TableCell className="hidden max-w-60 truncate font-mono text-xs sm:table-cell">{p.client_id}</TableCell>
                  <TableCell>{yes(p.enabled)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        ) : (
          <p className="text-sm text-muted-foreground">{tr("No providers configured.")}</p>
        )}
        <Button variant="outline" className="mt-3" onClick={() => setProvider(null)}>
          <PlusIcon data-icon="inline-start" />
          {tr("Add a provider")}
        </Button>
      </Section>

      <Section title={tr("Directories")} description={tr("LDAP or Active Directory. The password is verified there and never stored here.")}>
        {directories.length ? (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{tr("Directory")}</TableHead>
                <TableHead className="hidden sm:table-cell">URL</TableHead>
                <TableHead>{tr("Signs in to")}</TableHead>
                <TableHead className="hidden sm:table-cell">{tr("New accounts")}</TableHead>
                <TableHead>{tr("Enabled")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {directories.map((d) => (
                <TableRow key={d.name} className="cursor-default" onClick={() => setDirectory(d)}>
                  <TableCell className="font-medium">{d.name}</TableCell>
                  <TableCell className="hidden max-w-60 truncate font-mono text-xs sm:table-cell">{d.url}</TableCell>
                  <TableCell>{d.collection}</TableCell>
                  <TableCell className="hidden sm:table-cell">{d.provisioning}</TableCell>
                  <TableCell>{yes(d.enabled)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        ) : (
          <p className="text-sm text-muted-foreground">{tr("No directories connected.")}</p>
        )}
        <Button variant="outline" className="mt-3" onClick={() => setDirectory(null)}>
          <PlusIcon data-icon="inline-start" />
          {tr("Connect a directory")}
        </Button>
      </Section>

      {provider !== undefined && <ProviderSheet existing={provider} onClose={() => setProvider(undefined)} onSaved={load} />}
      {directory !== undefined && <DirectorySheet existing={directory} onClose={() => setDirectory(undefined)} onSaved={load} />}
    </Page>
  )
}

function ProviderSheet({ existing, onClose, onSaved }: { existing: Provider | null; onClose: () => void; onSaved: () => void }) {
  const [name, setName] = React.useState(existing?.name ?? "google")
  const [clientId, setClientId] = React.useState(existing?.client_id ?? "")
  const [secret, setSecret] = React.useState("")
  const [collection, setCollection] = React.useState(existing?.collection ?? "users")
  const [returns, setReturns] = React.useState((existing?.redirect_uris ?? []).join("\n"))
  const [defaults, setDefaults] = React.useState(JSON.stringify(existing?.defaults ?? {}, null, 2))
  const [advanced, setAdvanced] = React.useState(Boolean(existing?.auth_url))
  const [urls, setUrls] = React.useState({ auth_url: existing?.auth_url ?? "", token_url: existing?.token_url ?? "", userinfo_url: existing?.userinfo_url ?? "" })
  const known = PRESETS.includes(name.trim())

  const save = async () => {
    let parsed: unknown
    try {
      parsed = JSON.parse(defaults || "{}")
    } catch (e) {
      throw new Error(tr("Defaults are not valid JSON: {0}", (e as Error).message))
    }
    await api().send("/oauth/providers", {
      method: "POST",
      body: {
        name: name.trim(),
        client_id: clientId.trim(),
        // Left empty on an edit, the stored secret is kept.
        client_secret: secret,
        collection: collection.trim(),
        defaults: parsed,
        redirect_uris: returns.split(/\s+/).filter(Boolean),
        ...(advanced ? urls : {}),
      },
    })
    notify(tr("Sign-in with {0} saved", name.trim()))
    onSaved()
  }
  const remove = async () => {
    if (!(await ask(tr("Remove sign-in with {0}?", existing!.name), { yes: tr("Remove"), danger: true }))) return
    try {
      await api().send(`/oauth/providers/${existing!.name}`, { method: "DELETE" })
      onSaved()
      onClose()
    } catch (e) {
      complain(e)
    }
  }

  return (
    <EditSheet title={existing ? tr("Edit {0}", existing.name) : tr("Add a sign-in provider")} onSave={save} onClose={onClose} onRemove={existing ? remove : undefined}>
      <Field>
        <FieldLabel htmlFor="op-name">{tr("Provider")}</FieldLabel>
        <Input id="op-name" value={name} placeholder="google" onChange={(e) => setName(e.target.value)} />
        <FieldDescription>{known ? tr("A known provider: its endpoints are filled in for you.") : tr("Not a preset, so give its three URLs below.")}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel htmlFor="op-id">{tr("Client ID")}</FieldLabel>
        <Input id="op-id" autoComplete="off" data-1p-ignore data-lpignore="true" data-bwignore value={clientId} onChange={(e) => setClientId(e.target.value)} />
      </Field>
      <Field>
        <FieldLabel htmlFor="op-secret">{tr("Client secret")}</FieldLabel>
        <Input id="op-secret" type="password" autoComplete="new-password" data-1p-ignore data-lpignore="true" data-bwignore value={secret} onChange={(e) => setSecret(e.target.value)} />
        {existing && <FieldDescription>{tr("Leave empty to keep the one already stored.")}</FieldDescription>}
      </Field>
      <Field>
        <FieldLabel htmlFor="op-collection">{tr("Signs in to")}</FieldLabel>
        <Input id="op-collection" value={collection} onChange={(e) => setCollection(e.target.value)} />
        <FieldDescription>{tr("The collection an account belongs to.")}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel htmlFor="op-returns">{tr("Apps' return addresses")}</FieldLabel>
        <Textarea id="op-returns" value={returns} placeholder="myapp://auth" onChange={(e) => setReturns(e.target.value)} />
        <FieldDescription>{tr("Where a sign-in may return besides this site, one per line: a mobile app's own link, such as myapp://auth.")}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel htmlFor="op-defaults">{tr("Defaults")}</FieldLabel>
        <Textarea id="op-defaults" className="font-mono text-xs" value={defaults} onChange={(e) => setDefaults(e.target.value)} />
        <FieldDescription>{tr("Written into a new account, for fields your users collection requires that a provider knows nothing about.")}</FieldDescription>
      </Field>
      <p className="text-sm text-muted-foreground">
        {tr("Callback URL:")} <code className="font-mono text-xs break-all">{`${location.origin}/api/oauth/callback/${name.trim()}`}</code>. {tr("Give that to the provider exactly.")}
      </p>
      <label className="flex items-center gap-2 text-sm">
        <Switch checked={advanced} onCheckedChange={setAdvanced} />
        {tr("Set the endpoints myself")}
      </label>
      {advanced &&
        (
          [
            ["auth_url", tr("Authorization URL")],
            ["token_url", tr("Token URL")],
            ["userinfo_url", tr("Userinfo URL")],
          ] as const
        ).map(([key, label]) => (
          <Field key={key}>
            <FieldLabel htmlFor={`op-${key}`}>{label}</FieldLabel>
            <Input id={`op-${key}`} type="url" value={urls[key]} onChange={(e) => setUrls({ ...urls, [key]: e.target.value })} />
          </Field>
        ))}
    </EditSheet>
  )
}

function DirectorySheet({ existing, onClose, onSaved }: { existing: Directory | null; onClose: () => void; onSaved: () => void }) {
  const [draft, setDraft] = React.useState(JSON.stringify(existing ?? BLANK_DIRECTORY, null, 2))
  const save = async () => {
    let parsed: { name: string }
    try {
      parsed = JSON.parse(draft)
    } catch (e) {
      throw new Error(tr("That is not valid JSON: {0}", (e as Error).message))
    }
    await api().send("/directories", { method: "POST", body: parsed })
    notify(tr("Directory {0} saved", parsed.name))
    onSaved()
  }
  const disconnect = async () => {
    if (!(await ask(tr("Disconnect the directory “{0}”?", existing!.name), { yes: tr("Disconnect"), danger: true }))) return
    try {
      await api().send(`/directories/${existing!.name}`, { method: "DELETE" })
      onSaved()
      onClose()
    } catch (e) {
      complain(e)
    }
  }
  return (
    <EditSheet title={existing ? tr("Edit {0}", existing.name) : tr("Connect a directory")} onSave={save} onClose={onClose} onRemove={existing ? disconnect : undefined} removeLabel={tr("Disconnect")}>
      <p className="text-sm text-muted-foreground">
        {tr("The password is checked by binding as the user, so nothing from the directory is stored here.")} <code>provisioning</code> {tr("is")} <code>mirror</code> {tr("(keep a local record),")} <code>directory</code>{" "}
        {tr("(create accounts in LDAP), or")} <code>none</code> {tr("(admit nobody new). Leave")} <code>bind_password</code> {tr("empty to keep the stored one.")}
      </p>
      <Textarea aria-label={tr("Directory")} className="min-h-[420px] font-mono text-xs" value={draft} onChange={(e) => setDraft(e.target.value)} />
    </EditSheet>
  )
}
