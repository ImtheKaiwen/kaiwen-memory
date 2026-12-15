from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="CompileRequest")


@_attrs_define
class CompileRequest:
    """
    Attributes:
        session_id (str):
        base_context_id (None | str | Unset): Ask for a delta against this CONFIRMED context; otherwise a full package
            is returned.
        budget_tokens (int | None | Unset):
        destination (None | str | Unset):
        include_historical (bool | Unset):
        max_bytes (int | None | Unset):
        profile (None | str | Unset): `bootstrap`, `preferences`, `project`, `task` (default) or `detailed`.
        project_id (None | str | Unset):
        query (None | str | Unset):
    """

    session_id: str
    base_context_id: None | str | Unset = UNSET
    budget_tokens: int | None | Unset = UNSET
    destination: None | str | Unset = UNSET
    include_historical: bool | Unset = UNSET
    max_bytes: int | None | Unset = UNSET
    profile: None | str | Unset = UNSET
    project_id: None | str | Unset = UNSET
    query: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        session_id = self.session_id

        base_context_id: None | str | Unset
        if isinstance(self.base_context_id, Unset):
            base_context_id = UNSET
        else:
            base_context_id = self.base_context_id

        budget_tokens: int | None | Unset
        if isinstance(self.budget_tokens, Unset):
            budget_tokens = UNSET
        else:
            budget_tokens = self.budget_tokens

        destination: None | str | Unset
        if isinstance(self.destination, Unset):
            destination = UNSET
        else:
            destination = self.destination

        include_historical = self.include_historical

        max_bytes: int | None | Unset
        if isinstance(self.max_bytes, Unset):
            max_bytes = UNSET
        else:
            max_bytes = self.max_bytes

        profile: None | str | Unset
        if isinstance(self.profile, Unset):
            profile = UNSET
        else:
            profile = self.profile

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        query: None | str | Unset
        if isinstance(self.query, Unset):
            query = UNSET
        else:
            query = self.query

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "session_id": session_id,
            }
        )
        if base_context_id is not UNSET:
            field_dict["base_context_id"] = base_context_id
        if budget_tokens is not UNSET:
            field_dict["budget_tokens"] = budget_tokens
        if destination is not UNSET:
            field_dict["destination"] = destination
        if include_historical is not UNSET:
            field_dict["include_historical"] = include_historical
        if max_bytes is not UNSET:
            field_dict["max_bytes"] = max_bytes
        if profile is not UNSET:
            field_dict["profile"] = profile
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if query is not UNSET:
            field_dict["query"] = query

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        session_id = d.pop("session_id")

        def _parse_base_context_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        base_context_id = _parse_base_context_id(d.pop("base_context_id", UNSET))

        def _parse_budget_tokens(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        budget_tokens = _parse_budget_tokens(d.pop("budget_tokens", UNSET))

        def _parse_destination(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        destination = _parse_destination(d.pop("destination", UNSET))

        include_historical = d.pop("include_historical", UNSET)

        def _parse_max_bytes(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        max_bytes = _parse_max_bytes(d.pop("max_bytes", UNSET))

        def _parse_profile(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        profile = _parse_profile(d.pop("profile", UNSET))

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        def _parse_query(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        query = _parse_query(d.pop("query", UNSET))

        compile_request = cls(
            session_id=session_id,
            base_context_id=base_context_id,
            budget_tokens=budget_tokens,
            destination=destination,
            include_historical=include_historical,
            max_bytes=max_bytes,
            profile=profile,
            project_id=project_id,
            query=query,
        )

        return compile_request
