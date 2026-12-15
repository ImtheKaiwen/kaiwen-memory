from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="CandidateDto")


@_attrs_define
class CandidateDto:
    """A statement selected from a captured user message. It is not a memory.

    Attributes:
        class_ (str): `promote` or `review`.
        event_id (str):
        generator (str):
        id (str):
        kind (str):
        project_id (str):
        rule (str):
        rules_version (str):
        session_id (str):
        span_end (int):
        span_start (int): Byte range in the captured message.
        state (str): `pending`, `promoted`, `rejected`, `expired`, `duplicate` or `purged`.
        memory_id (None | str | Unset): The memory record, only once durably committed.
        reason (None | str | Unset):
        text (None | str | Unset): Exact source text; present only while pending.
    """

    class_: str
    event_id: str
    generator: str
    id: str
    kind: str
    project_id: str
    rule: str
    rules_version: str
    session_id: str
    span_end: int
    span_start: int
    state: str
    memory_id: None | str | Unset = UNSET
    reason: None | str | Unset = UNSET
    text: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        class_ = self.class_

        event_id = self.event_id

        generator = self.generator

        id = self.id

        kind = self.kind

        project_id = self.project_id

        rule = self.rule

        rules_version = self.rules_version

        session_id = self.session_id

        span_end = self.span_end

        span_start = self.span_start

        state = self.state

        memory_id: None | str | Unset
        if isinstance(self.memory_id, Unset):
            memory_id = UNSET
        else:
            memory_id = self.memory_id

        reason: None | str | Unset
        if isinstance(self.reason, Unset):
            reason = UNSET
        else:
            reason = self.reason

        text: None | str | Unset
        if isinstance(self.text, Unset):
            text = UNSET
        else:
            text = self.text

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "class": class_,
                "event_id": event_id,
                "generator": generator,
                "id": id,
                "kind": kind,
                "project_id": project_id,
                "rule": rule,
                "rules_version": rules_version,
                "session_id": session_id,
                "span_end": span_end,
                "span_start": span_start,
                "state": state,
            }
        )
        if memory_id is not UNSET:
            field_dict["memory_id"] = memory_id
        if reason is not UNSET:
            field_dict["reason"] = reason
        if text is not UNSET:
            field_dict["text"] = text

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        class_ = d.pop("class")

        event_id = d.pop("event_id")

        generator = d.pop("generator")

        id = d.pop("id")

        kind = d.pop("kind")

        project_id = d.pop("project_id")

        rule = d.pop("rule")

        rules_version = d.pop("rules_version")

        session_id = d.pop("session_id")

        span_end = d.pop("span_end")

        span_start = d.pop("span_start")

        state = d.pop("state")

        def _parse_memory_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        memory_id = _parse_memory_id(d.pop("memory_id", UNSET))

        def _parse_reason(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        reason = _parse_reason(d.pop("reason", UNSET))

        def _parse_text(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        text = _parse_text(d.pop("text", UNSET))

        candidate_dto = cls(
            class_=class_,
            event_id=event_id,
            generator=generator,
            id=id,
            kind=kind,
            project_id=project_id,
            rule=rule,
            rules_version=rules_version,
            session_id=session_id,
            span_end=span_end,
            span_start=span_start,
            state=state,
            memory_id=memory_id,
            reason=reason,
            text=text,
        )

        candidate_dto.additional_properties = d
        return candidate_dto

    @property
    def additional_keys(self) -> list[str]:
        return list(self.additional_properties.keys())

    def __getitem__(self, key: str) -> Any:
        return self.additional_properties[key]

    def __setitem__(self, key: str, value: Any) -> None:
        self.additional_properties[key] = value

    def __delitem__(self, key: str) -> None:
        del self.additional_properties[key]

    def __contains__(self, key: str) -> bool:
        return key in self.additional_properties
