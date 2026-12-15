from http import HTTPStatus
from typing import Any
from urllib.parse import quote

import httpx2

from ... import errors
from ...client import AuthenticatedClient, Client
from ...models.commit_summary_dto import CommitSummaryDto
from ...models.error_body import ErrorBody
from ...types import Response


def _get_kwargs(
    workspace_id: str,
    commit_ref: str,
) -> dict[str, Any]:

    _kwargs: dict[str, Any] = {
        "method": "get",
        "url": "/v1/workspaces/{workspace_id}/commits/{commit_ref}".format(
            workspace_id=quote(str(workspace_id), safe=""),
            commit_ref=quote(str(commit_ref), safe=""),
        ),
    }

    return _kwargs


def _parse_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> CommitSummaryDto | ErrorBody | None:
    if response.status_code == 200:
        response_200 = CommitSummaryDto.from_dict(response.json())

        return response_200

    if response.status_code == 400:
        response_400 = ErrorBody.from_dict(response.json())

        return response_400

    if response.status_code == 401:
        response_401 = ErrorBody.from_dict(response.json())

        return response_401

    if response.status_code == 404:
        response_404 = ErrorBody.from_dict(response.json())

        return response_404

    if response.status_code == 429:
        response_429 = ErrorBody.from_dict(response.json())

        return response_429

    if response.status_code == 503:
        response_503 = ErrorBody.from_dict(response.json())

        return response_503

    if client.raise_on_unexpected_status:
        raise errors.UnexpectedStatus(response.status_code, response.content)
    else:
        return None


def _build_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> Response[CommitSummaryDto | ErrorBody]:
    return Response(
        status_code=HTTPStatus(response.status_code),
        content=response.content,
        headers=response.headers,
        parsed=_parse_response(client=client, response=response),
    )


def sync_detailed(
    workspace_id: str,
    commit_ref: str,
    *,
    client: AuthenticatedClient,
) -> Response[CommitSummaryDto | ErrorBody]:
    """Inspect one commit: memory changes and evidence/relation/validity events. The reference is a
    sequence number, commit id, tag or head.

    Args:
        workspace_id (str):
        commit_ref (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[CommitSummaryDto | ErrorBody]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        commit_ref=commit_ref,
    )

    response = client.get_httpx_client().request(
        **kwargs,
    )

    return _build_response(client=client, response=response)


def sync(
    workspace_id: str,
    commit_ref: str,
    *,
    client: AuthenticatedClient,
) -> CommitSummaryDto | ErrorBody | None:
    """Inspect one commit: memory changes and evidence/relation/validity events. The reference is a
    sequence number, commit id, tag or head.

    Args:
        workspace_id (str):
        commit_ref (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        CommitSummaryDto | ErrorBody
    """

    return sync_detailed(
        workspace_id=workspace_id,
        commit_ref=commit_ref,
        client=client,
    ).parsed


async def asyncio_detailed(
    workspace_id: str,
    commit_ref: str,
    *,
    client: AuthenticatedClient,
) -> Response[CommitSummaryDto | ErrorBody]:
    """Inspect one commit: memory changes and evidence/relation/validity events. The reference is a
    sequence number, commit id, tag or head.

    Args:
        workspace_id (str):
        commit_ref (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[CommitSummaryDto | ErrorBody]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        commit_ref=commit_ref,
    )

    response = await client.get_async_httpx_client().request(**kwargs)

    return _build_response(client=client, response=response)


async def asyncio(
    workspace_id: str,
    commit_ref: str,
    *,
    client: AuthenticatedClient,
) -> CommitSummaryDto | ErrorBody | None:
    """Inspect one commit: memory changes and evidence/relation/validity events. The reference is a
    sequence number, commit id, tag or head.

    Args:
        workspace_id (str):
        commit_ref (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        CommitSummaryDto | ErrorBody
    """

    return (
        await asyncio_detailed(
            workspace_id=workspace_id,
            commit_ref=commit_ref,
            client=client,
        )
    ).parsed
