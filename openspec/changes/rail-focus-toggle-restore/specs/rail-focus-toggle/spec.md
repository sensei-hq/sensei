# rail-focus-toggle

**WHEN** the rail is in Focus mode, **THEN** `buildNavItems`
returns anchors, "Needs you" and any Add-ons group — no Review
group, no separator, no Settings entry.
**WHEN** Focus is off (the default), **THEN** the full rail
returns exactly as today.
**WHEN** a user chooses Focus in the sidebar Toggle, **THEN**
the Review group leaves the rail without a reload; choosing All
brings it back. The selected segment keeps its highlight on
hover and focus (rokkit zen-sumi ≥1.16.1 restates the selected
fill for selected+hover/focus).
