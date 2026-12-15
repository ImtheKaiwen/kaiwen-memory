from enum import StrEnum


class EvidenceKindDto(StrEnum):
    AGENT_ASSERTION = "agent_assertion"
    EXTERNAL_SOURCE = "external_source"
    FILE_CONTENT = "file_content"
    GIT_COMMIT = "git_commit"
    TEST_RESULT = "test_result"
    TOOL_RESULT = "tool_result"
    USER_DECISION = "user_decision"

    def __str__(self) -> str:
        return str(self.value)
