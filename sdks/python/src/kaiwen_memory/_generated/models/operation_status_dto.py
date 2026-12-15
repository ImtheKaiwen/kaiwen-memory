from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="OperationStatusDto")


@_attrs_define
class OperationStatusDto:
    """One logical operation as its owner may inspect it: identities, no content and no digest.

    Attributes:
        operation_id (str):
        recorded (bool): The vault recorded the operation (with its commit, checkpoint or accepted batch). False:
            nothing was written under this identity.
        redacted (bool): The request digest was removed by a redaction.
        committed_at (None | str | Unset):
        current_generation (None | str | Unset): The generation that is current for the conversation now; absent if none
            is.
        generation (None | str | Unset):
        result (None | str | Unset): commit, checkpoint or event.
        result_ref (None | str | Unset):
        session_id (None | str | Unset):
        state (None | str | Unset): committed, saved, or the state of an accepted batch (accepted, processing,
            processed,
            quarantined, rejected, gone). Only `committed` and `saved` mean the content is in memory.
        tool (None | str | Unset):
    """

    operation_id: str
    recorded: bool
    redacted: bool
    committed_at: None | str | Unset = UNSET
    current_generation: None | str | Unset = UNSET
    generation: None | str | Unset = UNSET
    result: None | str | Unset = UNSET
    result_ref: None | str | Unset = UNSET
    session_id: None | str | Unset = UNSET
    state: None | str | Unset = UNSET
    tool: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        operation_id = self.operation_id

        recorded = self.recorded

        redacted = self.redacted

        committed_at: None | str | Unset
        if isinstance(self.committed_at, Unset):
            committed_at = UNSET
        else:
            committed_at = self.committed_at

        current_generation: None | str | Unset
        if isinstance(self.current_generation, Unset):
            current_generation = UNSET
        else:
            current_generation = self.current_generation

        generation: None | str | Unset
        if isinstance(self.generation, Unset):
            generation = UNSET
        else:
            generation = self.generation

        result: None | str | Unset
        if isinstance(self.result, Unset):
            result = UNSET
        else:
            result = self.result

        result_ref: None | str | Unset
        if isinstance(self.result_ref, Unset):
            result_ref = UNSET
        else:
            result_ref = self.result_ref

        session_id: None | str | Unset
        if isinstance(self.session_id, Unset):
            session_id = UNSET
        else:
            session_id = self.session_id

        state: None | str | Unset
        if isinstance(self.state, Unset):
            state = UNSET
        else:
            state = self.state

        tool: None | str | Unset
        if isinstance(self.tool, Unset):
            tool = UNSET
        else:
            tool = self.tool

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "operation_id": operation_id,
                "recorded": recorded,
                "redacted": redacted,
            }
        )
        if committed_at is not UNSET:
            field_dict["committed_at"] = committed_at
        if current_generation is not UNSET:
            field_dict["current_generation"] = current_generation
        if generation is not UNSET:
            field_dict["generation"] = generation
        if result is not UNSET:
            field_dict["result"] = result
        if result_ref is not UNSET:
            field_dict["result_ref"] = result_ref
        if session_id is not UNSET:
            field_dict["session_id"] = session_id
        if state is not UNSET:
            field_dict["state"] = state
        if tool is not UNSET:
            field_dict["tool"] = tool

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        operation_id = d.pop("operation_id")

        recorded = d.pop("recorded")

        redacted = d.pop("redacted")

        def _parse_committed_at(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        committed_at = _parse_committed_at(d.pop("committed_at", UNSET))

        def _parse_current_generation(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        current_generation = _parse_current_generation(
            d.pop("current_generation", UNSET)
        )

        def _parse_generation(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        generation = _parse_generation(d.pop("generation", UNSET))

        def _parse_result(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        result = _parse_result(d.pop("result", UNSET))

        def _parse_result_ref(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        result_ref = _parse_result_ref(d.pop("result_ref", UNSET))

        def _parse_session_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        session_id = _parse_session_id(d.pop("session_id", UNSET))

        def _parse_state(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        state = _parse_state(d.pop("state", UNSET))

        def _parse_tool(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        tool = _parse_tool(d.pop("tool", UNSET))

        operation_status_dto = cls(
            operation_id=operation_id,
            recorded=recorded,
            redacted=redacted,
            committed_at=committed_at,
            current_generation=current_generation,
            generation=generation,
            result=result,
            result_ref=result_ref,
            session_id=session_id,
            state=state,
            tool=tool,
        )

        operation_status_dto.additional_properties = d
        return operation_status_dto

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
