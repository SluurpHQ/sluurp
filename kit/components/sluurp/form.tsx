import * as React from "react"
import { cn } from "cn"

import { Field, FieldContent, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field"

type Values = Record<string, unknown>
type Check = (value: any, values: Values) => string | null | undefined | false

/** What a control is given to be one of the form's fields: its id, value and the attributes that join it up. */
type ControlProps = {
  id: string
  name: string
  value: any
  onValueChange: (value: unknown) => void
  onBlur: () => void
  "aria-invalid": boolean
  "aria-describedby"?: string
}

/**
 * A form's values, checked field by field (when a field is left, and all of them on submit, the first wrong one
 * focused), drawn with shadcn's Field parts: a label (red with its message), the control, a description and the
 * message, joined up by `aria-describedby` and `aria-invalid`.
 *
 *     const form = useForm({ values: { email: "" }, validate: { email: (v) => !v.includes("@") && "An email address" }, onSubmit })
 *     <form.Form>
 *       <form.Field name="email" label="Email">{(p) => <Input type="email" {...p} value={p.value} onChange={(e) => p.onValueChange(e.target.value)} />}</form.Field>
 *       <Button type="submit" disabled={form.submitting}>Save</Button>
 *     </form.Form>
 */
export function useForm({ values: initial = {}, validate = {}, onSubmit }: { values?: Values; validate?: Record<string, Check>; onSubmit?: (values: Values) => unknown }) {
  const [values, setValues] = React.useState<Values>({ ...initial })
  const [errors, setErrors] = React.useState<Record<string, string>>({})
  const [touched, setTouched] = React.useState<Record<string, boolean>>({})
  const [submitting, setSubmitting] = React.useState(false)
  const ids = React.useRef(new Map<string, string>())
  // What the form's parts read as they draw: they are made once, so a control keeps its focus as it is typed in.
  const latest = React.useRef({ values, validate, onSubmit, errors, touched })
  latest.current = { values, validate, onSubmit, errors, touched }
  const check = (name: string, all: Values) => validate[name]?.(all[name], all) || null
  const set = (name: string, value: unknown) =>
    setValues((now) => {
      const next = { ...now, [name]: value }
      // A field already wrong is checked again as it is changed: its message goes as soon as it is right.
      setErrors((e) => {
        if (!e[name]) return e
        const said = check(name, next)
        const { [name]: _, ...rest } = e
        return said ? { ...e, [name]: said } : rest
      })
      return next
    })
  const submit = async (event?: React.FormEvent) => {
    event?.preventDefault()
    const { values, validate, onSubmit } = latest.current
    setTouched(Object.fromEntries(Object.keys(validate).map((n) => [n, true])))
    const failed: Record<string, string> = {}
    for (const name of Object.keys(validate)) {
      const said = validate[name]?.(values[name], values)
      if (said) failed[name] = said
    }
    setErrors(failed)
    const first = Object.keys(failed)[0]
    if (first) return document.getElementById(ids.current.get(first) ?? "")?.focus()
    setSubmitting(true)
    try {
      await onSubmit?.(values)
    } finally {
      setSubmitting(false)
    }
  }
  const reset = (to: Values = initial) => (setValues({ ...to }), setErrors({}), setTouched({}))

  const FormView = React.useCallback(
    ({ className, children, ...props }: Omit<React.ComponentProps<"form">, "onSubmit">) => (
      <form noValidate className={cn("grid gap-6", className)} onSubmit={(e) => void submit(e)} {...props}>
        {children}
      </form>
    ),
    [],
  )
  const FieldView = React.useCallback(({
    name,
    label,
    description,
    orientation = "vertical",
    className,
    children,
  }: {
    name: string
    label?: React.ReactNode
    description?: React.ReactNode
    orientation?: "vertical" | "horizontal" | "responsive"
    className?: string
    children: (props: ControlProps) => React.ReactNode
  }) => {
    const made = React.useId()
    const id = `form-${name}-${made.replace(/:/g, "")}`
    ids.current.set(name, id)
    const { values, errors, touched } = latest.current
    const message = touched[name] ? (errors[name] ?? null) : null
    const describedBy = [description && `${id}-description`, message && `${id}-message`].filter(Boolean).join(" ") || undefined
    const control = children({
      id,
      name,
      value: values[name],
      onValueChange: (v) => set(name, v),
      onBlur: () => {
        setTouched((t) => ({ ...t, [name]: true }))
        const said = check(name, latest.current.values)
        setErrors(({ [name]: _, ...rest }) => (said ? { ...rest, [name]: said } : rest))
      },
      "aria-invalid": !!message,
      "aria-describedby": describedBy,
    })
    const words = (
      <>
        {label && <FieldLabel htmlFor={id}>{label}</FieldLabel>}
        {description && <FieldDescription id={`${id}-description`}>{description}</FieldDescription>}
      </>
    )
    const said = <FieldError id={`${id}-message`}>{message}</FieldError>
    return (
      <Field data-invalid={!!message} orientation={orientation} className={className}>
        {orientation === "vertical" ? (
          <>
            {label && <FieldLabel htmlFor={id}>{label}</FieldLabel>}
            {control}
            {description && <FieldDescription id={`${id}-description`}>{description}</FieldDescription>}
            {said}
          </>
        ) : (
          <>
            <FieldContent>
              {words}
              {said}
            </FieldContent>
            {control}
          </>
        )}
      </Field>
    )
  }, [])
  return { values, errors, touched, submitting, set, get: (name: string) => values[name], submit: () => submit(), reset, valid: !Object.keys(errors).length, Form: FormView, Field: FieldView }
}

/**
 * One labelled control, outside any form: a label (a red * when required), a hint, and a message announced as it
 * appears; `control` is given the id its label points at, and the attributes that join them.
 */
export function FieldRow({
  label,
  hint,
  required = false,
  error,
  control,
  layout = "stack",
  className,
}: {
  label?: React.ReactNode
  hint?: React.ReactNode
  required?: boolean
  error?: string | null
  control: (props: { id: string; "aria-describedby"?: string; "aria-invalid"?: boolean; "aria-required"?: boolean }) => React.ReactNode
  layout?: "stack" | "row"
  className?: string
}) {
  const id = `field-${React.useId().replace(/:/g, "")}`
  const describedBy = [hint && `${id}-hint`, error && `${id}-error`].filter(Boolean).join(" ") || undefined
  const text = label && (
    <FieldLabel htmlFor={id}>
      {label}
      {required && (
        <span aria-hidden="true" className="text-destructive">
          *
        </span>
      )}
    </FieldLabel>
  )
  const note = hint && <FieldDescription id={`${id}-hint`}>{hint}</FieldDescription>
  const complaint = (
    <FieldError id={`${id}-error`} role="alert">
      {error || null}
    </FieldError>
  )
  const own = control({ id, "aria-describedby": describedBy, "aria-invalid": !!error || undefined, "aria-required": required || undefined })
  return (
    <Field data-invalid={!!error} orientation={layout === "row" ? "horizontal" : "vertical"} className={cn(layout === "row" && "justify-between", className)}>
      {layout === "row" ? (
        <>
          <FieldContent>
            {text}
            {note}
            {complaint}
          </FieldContent>
          {own}
        </>
      ) : (
        <>
          {text}
          {own}
          {note}
          {complaint}
        </>
      )}
    </Field>
  )
}
