# ADR chrysopoet/damper/zpmg: Account for actual holder memory in admission decisions

## Context

The work on “Count each holder's measured footprint in the decision, where it is larger than its permits” needs a clear condition for completion.

## Decision

Charge each holder the larger of measured footprint and reserved capacity.

## Consequences

Boundary cases show that excess usage prevents over-admission and a smaller reading never reduces the reservation.
