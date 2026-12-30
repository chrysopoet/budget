+++
id = "chrysopoet/damper/zpmg"
area = "quality"

[[claim]]
id = "c1"
text = "Boundary cases show that excess usage prevents over-admission and a smaller reading never reduces the reservation."
check = "test crates/damper/tests/rules.rs::each_live_holder_costs_at_least_its_permits_and_at_least_its_footprint"
+++
# Account for actual holder memory in admission decisions

## Context

The work on “Count each holder's measured footprint in the decision, where it is larger than its permits” needs a clear condition for completion.

## Current State

Charge each holder the larger of measured footprint and reserved capacity.

## Consequences

Boundary cases show that excess usage prevents over-admission and a smaller reading never reduces the reservation.
