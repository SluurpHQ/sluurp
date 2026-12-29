import { useState } from "react"
import { ShoppingBagIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Scheduler, type ScheduleSlot } from "@/components/sluurp/scheduler"
import { CartDrawer, CategoryFilters, ProductDetail, ProductGrid, RatingInput, type CartLine, type Product } from "@/components/sluurp/shop"

const picture = (seed: number) => `https://picsum.photos/seed/shop${seed}/600/750`
const PRODUCTS: Product[] = [
  { id: "1", name: "Linen shirt", detail: "Sand", price: "€48", image: picture(1), rating: 4.5, reviews: 32, tag: "New" },
  { id: "2", name: "Wool scarf", detail: "Oat", price: "€36", was: "€45", image: picture(2), rating: 4, reviews: 12, tag: "−20%" },
  { id: "3", name: "Canvas tote", detail: "Ink", price: "€24", image: picture(3), soldOut: true },
  { id: "4", name: "Field cap", detail: "Olive", price: "€22", image: picture(4), rating: 5, reviews: 4 },
]

export const shop = {
  Grid: () => {
    const [cart, setCart] = useState<CartLine[]>([])
    const [open, setOpen] = useState(false)
    return (
      <div className="grid gap-4">
        <Button variant="outline" className="w-fit" onClick={() => setOpen(true)}>
          <ShoppingBagIcon />
          Cart ({cart.reduce((n, l) => n + l.quantity, 0)})
        </Button>
        <ProductGrid
          products={PRODUCTS}
          onAdd={(p) =>
            setCart((all) => {
              const had = all.find((l) => l.id === p.id)
              return had ? all.map((l) => (l === had ? { ...l, quantity: l.quantity + 1 } : l)) : [...all, { id: p.id, name: p.name, detail: p.detail, image: p.image, price: p.price, quantity: 1 }]
            })
          }
        />
        <CartDrawer
          open={open}
          onOpenChange={setOpen}
          lines={cart}
          onQuantity={(line, n) => setCart((all) => (n ? all.map((l) => (l.id === line.id ? { ...l, quantity: n } : l)) : all.filter((l) => l.id !== line.id)))}
          summary={{ rows: [{ label: "Shipping", value: "Free" }], total: "—", note: "Taxes calculated at checkout." }}
        />
      </div>
    )
  },
  Detail: () => (
    <ProductDetail
      product={{ ...PRODUCTS[0]!, images: [picture(1), picture(5), picture(6)], description: "Washed linen, cut loose.", details: [{ label: "Material", value: "100% linen" }, { label: "Made in", value: "Portugal" }] }}
      options={[
        { id: "colour", label: "Colour", values: [{ value: "sand", label: "Sand", swatch: "#d8c7a8" }, { value: "ink", label: "Ink", swatch: "#2a2f3a" }] },
        { id: "size", label: "Size", values: ["S", "M", "L"].map((s) => ({ value: s, label: s })) },
      ]}
    />
  ),
  Filters: () => (
    <CategoryFilters
      className="max-w-xs"
      groups={[
        { id: "colour", label: "Colour", options: [{ value: "sand", label: "Sand", count: 12 }, { value: "oat", label: "Oat", count: 4 }] },
        { id: "size", label: "Size", options: ["S", "M", "L"].map((s) => ({ value: s, label: s })) },
      ]}
    />
  ),
  "Rating input": () => <RatingInput of="the shirt" size="lg" />,
}

export const scheduler = {
  Default: () => {
    const [slots, setSlots] = useState<ScheduleSlot[]>([
      { id: "a", row: "r1", start: 9 * 60, end: 10 * 60 + 30, title: "Maths", kind: "class", meta: "24" },
      { id: "b", row: "r1", start: 11 * 60, end: 12 * 60, title: "Staff", kind: "meeting" },
      { id: "c", row: "r2", start: 10 * 60, end: 11 * 60 + 15, title: "Science", kind: "class", meta: "18" },
      { id: "d", row: "r3", start: 13 * 60, end: 15 * 60, title: "Exam", kind: "exam" },
    ])
    return (
      <Scheduler
        rowsLabel="Rooms"
        rows={[
          { id: "r1", label: "Room 1", meta: "30 seats" },
          { id: "r2", label: "Lab", meta: "20 seats" },
          { id: "r3", label: "Hall", meta: "120 seats" },
        ]}
        kinds={{ class: { label: "Class", color: "var(--chart-1)" }, meeting: { label: "Meeting", color: "var(--chart-2)" }, exam: { label: "Exam", color: "var(--chart-3)" } }}
        slots={slots}
        onSlotsChange={setSlots}
      />
    )
  },
}
