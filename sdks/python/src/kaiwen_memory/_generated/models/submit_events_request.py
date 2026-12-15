from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.event_submit_dto import EventSubmitDto


T = TypeVar("T", bound="SubmitEventsRequest")


@_attrs_define
class SubmitEventsRequest:
    """
    Attributes:
        events (list[EventSubmitDto]):
    """

    events: list[EventSubmitDto]

    def to_dict(self) -> dict[str, Any]:
        events = []
        for events_item_data in self.events:
            events_item = events_item_data.to_dict()
            events.append(events_item)

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "events": events,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.event_submit_dto import EventSubmitDto

        d = dict(src_dict)
        events = []
        _events = d.pop("events")
        for events_item_data in _events:
            events_item = EventSubmitDto.from_dict(events_item_data)

            events.append(events_item)

        submit_events_request = cls(
            events=events,
        )

        return submit_events_request
