// Every story, by component.
import type { ComponentType } from "react"
import * as basics from "./basics"
import * as pieces from "./pieces"
import * as inputs from "./inputs"
import * as more from "./more"
import * as tools from "./tools"
import * as social from "./social"
import * as chat from "./chat"
import * as charts from "./charts"
import * as hierarchy from "./charts-hierarchy"
import * as field from "./charts-field"
import * as maps from "./charts-map"
import * as three from "./charts-3d"
import * as data from "./data"
import * as sheet from "./sheet"
import * as forms from "./forms"
import * as theme from "./theme"
import * as layout from "./layout"
import * as site from "./site"
import * as commerce from "./commerce"
import * as motionStories from "./motion"
import * as glass from "./glass"
import * as board from "./board"
import * as illustration from "./illustration"
import * as viewStories from "./views"
import monthSwitcher from "./month-switcher"

export const stories: Record<string, Record<string, ComponentType>> = {
  "Agent ask field": chat.agentAskField,
  "Agent tool steps": chat.agentToolSteps,
  "App header": pieces.appHeader,
  "Auth card": pieces.authCard,
  "Auto layout": layout.autoLayout,
  "Box plot": charts.boxPlot,
  Candlestick: charts.candlestick,
  Autocomplete: more.autocomplete,
  Changelog: basics.changelog,
  "Chat panel": chat.chatPanel,
  "Code view": tools.codeView,
  "Colour picker": more.colorPicker,
  Contour: field.contour,
  Composer: chat.composer,
  "Date picker": inputs.datePicker,
  "Description list": basics.descriptionList,
  "Emoji picker": social.emojiPicker,
  "Error card": pieces.errorCard,
  Fact: basics.fact,
  Feed: basics.feed,
  Flow: layout.flow,
  "Field row": forms.fieldRow,
  "File tabs": tools.fileTabs,
  Form: forms.form,
  "Form dialog": pieces.formDialog,
  Funnel: hierarchy.funnel,
  "Geo map": maps.geoMap,
  Heading: basics.heading,
  Heatmap: field.heatmap,
  Histogram: charts.histogram,
  Illustration: illustration.illustration,
  "Infinite canvas": board.infiniteCanvas,
  Layouts: layout.layouts,
  Lightbox: pieces.lightbox,
  "Liquid glass": glass.liquidGlass,
  "Link card": basics.linkCard,
  Markdown: chat.markdown,
  Marketing: site.marketing,
  "Mesh 3D": three.mesh3D,
  "Month switcher": monthSwitcher,
  "Motion scenes": motionStories.motion,
  "Notification bell": tools.notificationBell,
  "Notification stack": social.notificationStack,
  "Number input": inputs.numberInput,
  "Palette editor": theme.paletteEditor,
  Parallel: field.parallel,
  "Polar bars": field.polarBars,
  Questionnaire: social.questionnaire,
  "Review panel": chat.reviewPanel,
  Sankey: hierarchy.sankey,
  "Scatter 3D": three.scatter3D,
  Scheduler: commerce.scheduler,
  "Scroll reveal": tools.scrollReveal,
  "Scroll row": pieces.scrollRow,
  "Scrub slider": inputs.scrubSlider,
  Settings: basics.settings,
  Shop: commerce.shop,
  "Smart table": data.smartTable,
  Spreadsheet: sheet.spreadsheet,
  Splom: field.splom,
  "Stacked list": basics.stackedList,
  Stat: basics.stat,
  Steps: basics.steps,
  Sunburst: hierarchy.sunburst,
  Surface: three.surface,
  "Tab bar": more.tabBar,
  "Tag input": inputs.tagInput,
  Template: site.template,
  Ternary: field.ternary,
  "Tile map": maps.tileMap,
  Text: basics.text,
  "Theme picker": theme.themePicker,
  "Time ago": pieces.timeAgo,
  "Time picker": inputs.timePicker,
  "Timeline steps": more.timelineSteps,
  Treemap: hierarchy.treemap,
  Views: viewStories.views,
  Waterfall: charts.waterfall,
  "Zoom bar": tools.zoomBar,
}
