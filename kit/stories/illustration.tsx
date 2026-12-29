import { Illustration } from "@/components/sluurp/illustration"

const KINDS = ["characters", "face", "blob", "sparkle", "rings", "dots", "squiggle", "scallop", "capsules"] as const

export const illustration = {
  Kinds: () => (
    <div className="grid grid-cols-2 gap-4 sm:grid-cols-3">
      {KINDS.map((kind) => (
        <figure key={kind} className="grid gap-2">
          <Illustration kind={kind} seed={7} shade className="rounded-lg bg-muted/40 p-3" />
          <figcaption className="text-xs text-muted-foreground">{kind}</figcaption>
        </figure>
      ))}
    </div>
  ),
  Faces: () => (
    <div className="grid grid-cols-4 gap-4">
      {(["happy", "calm", "sad", "surprised"] as const).map((mood) => (
        <Illustration key={mood} kind="face" mood={mood} colours={["#7ce8c0"]} label={`A ${mood} face`} />
      ))}
    </div>
  ),
}
