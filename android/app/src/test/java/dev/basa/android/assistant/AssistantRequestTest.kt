package dev.basa.android.assistant

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.io.File
import java.nio.file.Files
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.AssistantTurnEvent
import uniffi.basa_ffi.AssistantTurnEventKind
import uniffi.basa_ffi.FfiAssistantCommand
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEvent
import uniffi.basa_ffi.FfiAssistantOutcome
import uniffi.basa_ffi.FfiAssistantProvider
import uniffi.basa_ffi.FfiAssistantScope
import uniffi.basa_ffi.FfiPageRef

class AssistantRequestTest {
    private val provided = AssistantSentContext(
        scope = FfiAssistantScope.PROVIDED,
        pageId = null,
        addedPageIds = emptyList(),
        quoteFingerprint = null,
        calendar = false,
        selection = null,
    )

    private fun exchange(
        prompt: String,
        answer: String,
        context: AssistantSentContext = provided,
        editIds: List<String> = emptyList(),
        notices: List<String> = emptyList(),
        filing: Boolean = false,
        uncertain: Boolean = notices.isNotEmpty(),
    ) = AssistantExchange(
        id = "e-$prompt",
        prompt = prompt,
        answer = answer,
        pages = emptyList(),
        editIds = editIds,
        notices = notices,
        lookups = emptyList(),
        drafts = emptyList(),
        outcome = FfiAssistantOutcome.ANSWERED,
        allowEdits = false,
        uncertain = uncertain,
        filing = filing,
        atMs = 1L,
        context = context,
    )

    @Test
    fun composingTextIsNotPersistedAndTypingAheadSurvivesEvenWhenIdentical() {
        val chat = AssistantConversation("chat", draft = "질문\n하나")
        chat.field = chat.field.copy(composition = TextRange(3, 5))
        assertNull(chat.draftInput())
        chat.field = chat.field.copy(selection = TextRange(2), composition = null)
        val sent = requireNotNull(chat.draftInput())
        assertEquals(2u, sent.selectionEnd)
        chat.submitted()
        assertNull(chat.draftInput())
        chat.field = TextFieldValue(sent.text, TextRange(2))
        val next = requireNotNull(chat.draftInput())
        assertTrue(next.generation > sent.generation)
        chat.answered(exchange(sent.text, "답변"))
        assertEquals(sent.text, chat.draft)
        assertEquals(TextRange(2), chat.field.selection)
    }

    @Test
    fun activityCountsCompletedLookupsNotSuppliedPagesHitsOrFailedReads() {
        val events = listOf(
            AssistantTurnEvent(1uL, AssistantTurnEventKind.TOOL_STARTED, "Searching for soup"),
            AssistantTurnEvent(2uL, AssistantTurnEventKind.TOOL_FINISHED, "Searching for soup · 9 results"),
            AssistantTurnEvent(3uL, AssistantTurnEventKind.TOOL_FINISHED, "Reading Recipe"),
            AssistantTurnEvent(4uL, AssistantTurnEventKind.TOOL_ERROR, "Reading Ingredients"),
            AssistantTurnEvent(5uL, AssistantTurnEventKind.TOOL_FINISHED, "Searching earlier chats for soup"),
        )
        assertEquals(AssistantActivity(1, 1, 1, 1), activityCounts(events))
    }

    @Test
    fun pagePromptStaysReviewOnlyOnResume() {
        val conversation = AssistantConversation(
            id = "conversation-1",
            pageOrigin = true,
            pagePrompt = "Check this note",
            exchanges = listOf(exchange("Check this note", "Done")),
            model = "model-a",
            who = "who-a",
            createdAt = 1L,
            updatedAt = 2L,
        )
        conversation.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, conversation.editMode)
        assertTrue(conversation.allowEdits)
        assertTrue(conversation.proposeOnly)

        val restored = decodeConversation(encodeConversation(conversation, 2L), "conversation-1")
        assertTrue(restored.pageOrigin)
        restored.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, restored.editMode)
        assertTrue(restored.proposeOnly)

        val sent = sentFor(
            conversation = restored,
            allowEdits = restored.allowEdits,
            proposeOnly = restored.proposeOnly,
        )
        val request = request("request-1", sent)
        assertEquals("request-1", request.requestId)
        assertTrue(request.allowEdits)
        assertTrue(request.proposeOnly)
    }

    @Test
    fun oneSendPrivilegeExpiresEvenOnFailure() {
        val conversation = AssistantConversation(id = "conversation-2", model = "m", who = "w")
        conversation.mode = AssistantEditMode.REVIEW
        conversation.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        assertEquals(AssistantEditMode.SAVE_TEXT, conversation.editMode)
        assertFalse(conversation.proposeOnly)

        // A dispatch consumes the one-send override before the provider answers, so a failure keeps the safe mode.
        conversation.consumeNextMode()
        assertEquals(AssistantEditMode.REVIEW, conversation.editMode)
        assertTrue(conversation.proposeOnly)
        assertTrue(conversation.allowEdits)

        val answersOnly = AssistantConversation(id = "conversation-3")
        answersOnly.mode = AssistantEditMode.ANSWERS
        answersOnly.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        assertEquals(AssistantEditMode.SAVE_TEXT, answersOnly.editMode)
        answersOnly.consumeNextMode()
        assertEquals(AssistantEditMode.ANSWERS, answersOnly.editMode)
        assertFalse(answersOnly.allowEdits)

        val pageOrigin = AssistantConversation(id = "conversation-4", pageOrigin = true)
        pageOrigin.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, pageOrigin.editMode)
        assertTrue(pageOrigin.proposeOnly)

        var readOnly = true
        val deviceReadOnly = AssistantConversation(id = "conversation-5")
        deviceReadOnly.readOnly = { readOnly }
        deviceReadOnly.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, deviceReadOnly.editMode)
        assertTrue(deviceReadOnly.proposeOnly)
        readOnly = false
    }

    @Test
    fun reloadKeepsForeignConversationAnswersOnly() {
        val conversation = AssistantConversation(id = "conversation-10", model = "m", who = "who-a")
        conversation.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.SAVE_TEXT, conversation.editMode)
        conversation.refreshForeign("who-b")
        assertTrue(conversation.foreign)
        assertEquals(AssistantEditMode.ANSWERS, conversation.editMode)
        assertNull(conversation.nextMode)
        conversation.mode = AssistantEditMode.SAVE_TEXT
        conversation.refreshForeign("who-a")
        assertFalse(conversation.foreign)
        assertEquals(AssistantEditMode.SAVE_TEXT, conversation.editMode)
    }

    @Test
    fun oneTimeGrantIsConsumedOnceByItsIdentity() {
        val conversation = AssistantConversation(id = "conversation-11", model = "m", who = "w")
        conversation.mode = AssistantEditMode.REVIEW
        conversation.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        val preview = conversation.controlState()
        assertNotNull(preview.grantId)
        assertEquals(AssistantEditMode.SAVE_TEXT, preview.editMode)
        assertTrue(conversation.claimSend(preview))
        assertEquals(AssistantEditMode.REVIEW, conversation.editMode)
        assertFalse(conversation.claimSend(preview))

        val persistent = AssistantConversation(id = "conversation-12", model = "m", who = "w")
        persistent.mode = AssistantEditMode.SAVE_TEXT
        val persistentControls = persistent.controlState()
        assertNull(persistentControls.grantId)
        assertTrue(persistent.claimSend(persistentControls))
        assertEquals(AssistantEditMode.SAVE_TEXT, persistent.editMode)
        assertTrue(persistent.claimSend(persistentControls))

        val changed = AssistantConversation(id = "conversation-13", model = "m", who = "w")
        changed.mode = AssistantEditMode.REVIEW
        changed.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        val beforeScope = changed.controlState()
        changed.connections = listOf("extra")
        assertFalse(changed.claimSend(beforeScope))
        assertEquals(AssistantEditMode.SAVE_TEXT, changed.editMode)
    }

    @Test
    fun retryIntersectsRemovedPageSelectionAndConnections() {
        val last = AssistantSentContext(
            scope = FfiAssistantScope.WORKSPACE,
            pageId = "page-1",
            addedPageIds = listOf("page-1", "root-2"),
            quoteFingerprint = selectionFingerprint("quote"),
            calendar = false,
            selection = "quote",
        )
        val kept = retryScope(last, "page-1", true, "quote", true, listOf("page-1", "root-2"), true) { true }
        assertEquals("page-1", kept.pageId)
        assertEquals("quote", kept.selection)
        assertEquals(listOf("page-1", "root-2"), kept.connections)
        assertEquals(FfiAssistantScope.WORKSPACE, kept.scope)

        val removedPage = retryScope(last, "page-1", false, "quote", true, listOf("page-1", "root-2"), true) { true }
        assertNull(removedPage.pageId)
        assertNull(removedPage.selection)
        assertEquals(listOf("page-1", "root-2"), removedPage.connections)

        val narrowed = retryScope(last, "page-1", true, "quote", false, listOf("root-2"), false) { it != "page-1" }
        assertNull(narrowed.pageId)
        assertNull(narrowed.selection)
        assertEquals(listOf("root-2"), narrowed.connections)
        assertEquals(FfiAssistantScope.PROVIDED, narrowed.scope)
    }

    @Test
    fun foreignModelCannotInheritTurns() {
        val config = FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", "model-a")
        val whoA = assistantIdentityWho(config, "generation-a")
        val whoModelB = assistantIdentityWho(config.copy(model = "model-b"), "generation-a")
        val whoKeyB = assistantIdentityWho(config, "generation-b")
        assertTrue(whoA != whoModelB)
        assertTrue(whoA != whoKeyB)

        val conversation = AssistantConversation(
            id = "conversation-6",
            exchanges = listOf(exchange("q", "a")),
            model = "model-a",
            who = whoA,
        )
        assertFalse(conversationIsForeign(conversation, whoA))
        assertTrue(conversationIsForeign(conversation, whoModelB))
        assertTrue(conversationIsForeign(conversation, whoKeyB))
        assertTrue(conversationIsForeign(conversation, ""))

        val restored = decodeConversation(encodeConversation(conversation))
        assertEquals(whoA, restored.who)
        assertEquals("model-a", restored.model)
        assertTrue(conversationIsForeign(restored, whoModelB))
        assertFalse(conversationIsForeign(restored, whoA))
    }

    @Test
    fun requestKeepsNamedArgumentsAndSnapshotsLists() {
        val events = mutableListOf(FfiAssistantEvent("Meeting", "2026-12-28", "2026-12-29", "Work"))
        val sent = Sent(
            prompt = "What is open?",
            scope = FfiAssistantScope.WORKSPACE,
            events = events,
            localDate = "2026-12-28",
            pageId = "page-1",
            addedPageIds = listOf("page-1", "root-2"),
            selection = "quote",
            accountGeneration = 42uL, replyTo = "old-id", replyPrompt = "Hi",
            allowEdits = true,
            proposeOnly = false,
            conversationId = "conversation-7",
            replaceLast = false,
            filing = false,
            editMode = AssistantEditMode.SAVE_TEXT,
            config = FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", "m"),
            identity = "who",
            quoteFingerprint = selectionFingerprint("quote"),
            calendarIncluded = true,
            pageIncluded = true,
            pageOrigin = false,
            controls = AssistantControlState(
                editMode = AssistantEditMode.SAVE_TEXT,
                grantId = null,
                pageId = "page-1",
                includePage = true,
                selection = "quote",
                includeSelection = true,
                connections = listOf("page-1", "root-2"),
                searchWorkspace = true,
                includeCalendar = false,
                filing = false,
                draft = "What is open?",
                replyTo = "old-id", useEarlier = true, excludedFacts = listOf("f1"),
            ),
            generation = 0uL,
            calendarGeneration = null,
        )
        val request = request("request-2", sent)
        events.clear()
        assertEquals("request-2", request.requestId)
        assertEquals(FfiAssistantScope.WORKSPACE, request.scope)
        assertEquals(1, request.events.size)
        assertEquals("Meeting", request.events[0].title)
        assertEquals("2026-12-28", request.localDate)
        assertEquals("What is open?", request.prompt)
        assertEquals("page-1", request.pageId)
        assertEquals(listOf("page-1", "root-2"), request.addedPageIds)
        assertEquals("quote", request.selection)
        assertEquals("conversation-7", request.conversationId)
        assertEquals(42uL, request.accountGeneration)
        assertEquals("old-id", request.replyTo)
        assertTrue(request.useEarlier)
        assertEquals(listOf("f1"), request.excludedFactIds)
        assertTrue(request.allowEdits)
        assertFalse(request.proposeOnly)

        val providedSent = sent.copyForTest(scope = FfiAssistantScope.PROVIDED)
        assertTrue(request("request-3", providedSent).events.isEmpty())
    }

    @Test
    fun endpointsResolvePresetsLocalServersAndIPv6() {
        assertEquals("https://api.openai.com/v1", AssistantService.OPEN_AI.endpoint("ignored"))
        assertEquals("https://api.anthropic.com/v1", AssistantService.CLAUDE.endpoint(""))
        assertEquals("https://generativelanguage.googleapis.com/v1beta/openai", AssistantService.GEMINI.endpoint(""))
        assertEquals("https://openrouter.ai/api/v1", AssistantService.OPEN_ROUTER.endpoint(""))

        assertEquals("http://mybox:11434/v1", AssistantService.OLLAMA.endpoint("mybox"))
        assertEquals("http://mybox:11434/v1", AssistantService.OLLAMA.endpoint(" mybox "))
        assertEquals("http://mybox:9999/v1", AssistantService.OLLAMA.endpoint("mybox:9999"))
        assertEquals("http://mybox/v1", AssistantService.OLLAMA.endpoint("mybox/v1"))
        assertEquals("http://localhost:1234/v1", AssistantService.LM_STUDIO.endpoint("localhost"))
        assertEquals("http://[::1]:11434/v1", AssistantService.OLLAMA.endpoint("::1"))
        assertEquals("http://[::1]:11434/v1", AssistantService.OLLAMA.endpoint("[::1]"))
        assertEquals("http://[::1]:9999/v1", AssistantService.OLLAMA.endpoint("[::1]:9999"))
        assertEquals("http://example.com:1234/custom/v1", AssistantService.OLLAMA.endpoint("http://example.com:1234/custom/v1"))

        assertEquals("https://example.com", AssistantService.OTHER.endpoint("example.com"))
        assertEquals("https://example.com/v1", AssistantService.OTHER.endpoint("example.com/v1"))
        assertEquals("https://[2001:db8::1]", AssistantService.OTHER.endpoint("2001:db8::1"))
        assertEquals("http://localhost:11434/v1", AssistantService.OTHER.endpoint("http://localhost:11434/v1"))

        assertEquals(AssistantService.OPEN_AI to "", AssistantService.matching("https://api.openai.com/v1"))
        assertEquals(AssistantService.OLLAMA to "localhost", AssistantService.matching("http://localhost:11434/v1"))
        assertEquals(AssistantService.LM_STUDIO to "localhost", AssistantService.matching("http://localhost:1234/v1"))
        assertEquals(AssistantService.OLLAMA to "::1", AssistantService.matching("http://[::1]:11434/v1"))
        assertEquals(AssistantService.OTHER to "https://example.com/v1", AssistantService.matching("https://example.com/v1"))
    }

    @Test
    fun endpointValidationMatchesLocalOnlyCleartextRule() {
        assertEquals(AssistantEndpointProblem.MISSING, assistantEndpointProblem("  ", false))
        assertEquals(AssistantEndpointProblem.BAD_SCHEME, assistantEndpointProblem("ftp://localhost/v1", false))
        assertEquals(AssistantEndpointProblem.USER_INFO, assistantEndpointProblem("https://user:pass@example.com/v1", false))
        assertEquals(AssistantEndpointProblem.QUERY, assistantEndpointProblem("https://example.com/v1?x=1", false))
        assertEquals(AssistantEndpointProblem.FRAGMENT, assistantEndpointProblem("https://example.com/v1#a", false))
        assertEquals(AssistantEndpointProblem.CONTROL, assistantEndpointProblem("https://example.com/v1\nx", false))
        assertEquals(AssistantEndpointProblem.BAD_HOST, assistantEndpointProblem("https:///v1", false))
        assertEquals(AssistantEndpointProblem.BAD_HOST, assistantEndpointProblem("https://example.com:99999/v1", false))
        assertEquals(AssistantEndpointProblem.HTTP_NOT_LOCAL, assistantEndpointProblem("http://example.com/v1", false))
        assertEquals(AssistantEndpointProblem.KEY_ON_HTTP, assistantEndpointProblem("http://localhost:11434/v1", true))
        assertNull(assistantEndpointProblem("http://localhost:11434/v1", false))
        assertNull(assistantEndpointProblem("http://192.168.0.5:11434/v1", false))
        assertNull(assistantEndpointProblem("http://[fe80::1]:11434/v1", false))
        assertNull(assistantEndpointProblem("https://example.com/v1", true))
        assertNull(assistantEndpointProblem("https://user-name.example.com/v1", true))
    }

    @Test
    fun historyRoundTripKeepsFieldsAndUnreadableFilesAreRetained() {
        val directory = Files.createTempDirectory("basa-assistant-history").toFile()
        try {
            val pages = listOf(FfiPageRef("p1", "Page One", "doc", listOf("Root"), 123.0))
            val drafts = listOf(FfiAssistantEvent("Draft", "2026-12-28", "2026-12-29", "Work"))
            val sentContext = AssistantSentContext(
                scope = FfiAssistantScope.WORKSPACE,
                pageId = "p1",
                addedPageIds = listOf("root"),
                quoteFingerprint = selectionFingerprint("selected"),
                calendar = true,
                selection = null,
            )
            val conversation = AssistantConversation(
                id = "conversation-8",
                pageOrigin = true,
                pagePrompt = null,
                exchanges = listOf(
                    AssistantExchange(
                        id = "e1",
                        prompt = "question",
                        answer = "answer",
                        pages = pages,
                        editIds = listOf("edit-1"),
                        notices = listOf("notice"),
                        lookups = listOf("lookup"),
                        drafts = drafts,
                        outcome = FfiAssistantOutcome.ANSWERED,
                        allowEdits = true,
                        uncertain = true,
                        filing = true,
                        atMs = 500L,
                        context = sentContext,
                    ),
                ),
                savedPageId = "saved-page",
                savedCount = 1,
                model = "model-a",
                who = "who-a",
                createdAt = 400L,
                updatedAt = 500L,
            )
            val history = AssistantHistory(directory)
            File(directory, "conversations/${conversation.id}.json").apply { parentFile!!.mkdirs(); writeText(encodeConversation(conversation)) }
            val broken = File(directory, "conversations/broken.json")
            broken.writeText("{")
            val loaded = history.load()
            assertEquals(1, loaded.conversations.size)
            assertTrue(loaded.problems.any { it.contains("broken.json") })
            assertTrue(broken.exists())
            val restored = loaded.conversations.single()
            assertEquals("conversation-8", restored.id)
            assertTrue(restored.pageOrigin)
            assertEquals("saved-page", restored.savedPageId)
            assertEquals(1, restored.savedCount)
            assertEquals("model-a", restored.model)
            assertEquals("who-a", restored.who)
            val item = restored.exchanges.single()
            assertEquals("question", item.prompt)
            assertEquals("answer", item.answer)
            assertEquals(listOf("edit-1"), item.editIds)
            assertEquals(listOf("notice"), item.notices)
            assertEquals(listOf("lookup"), item.lookups)
            assertEquals("Draft", item.drafts.single().title)
            assertEquals("p1", item.pages.single().id)
            assertEquals("Page One", item.pages.single().title)
            assertEquals("Root", item.pages.single().path.single())
            assertTrue(item.uncertain)
            assertTrue(item.filing)
            assertTrue(item.shownOnly)
            assertEquals(2u, restored.importRecord().filedTurns)
            assertTrue(item.allowEdits)
            assertEquals(FfiAssistantScope.WORKSPACE, item.context.scope)
            assertEquals(listOf("root"), item.context.addedPageIds)
            assertTrue(item.context.calendar)
            assertNull(item.context.selection)
            assertNotNull(item.context.quoteFingerprint)

            history.forget("conversation-8")
            assertFalse(File(directory, "conversations/conversation-8.json").exists())
            assertTrue(broken.exists())
        } finally {
            directory.deleteRecursively()
        }
    }

    @Test
    fun legacyImportNeverPrunesUnmigratedFiles() {
        val directory = Files.createTempDirectory("basa-assistant-history-limit").toFile()
        try {
            val history = AssistantHistory(directory)
            val folder = File(directory, "conversations")
            folder.mkdirs()
            for (index in 0 until 53) {
                val conversation = AssistantConversation(
                    id = "conversation-$index",
                    exchanges = listOf(exchange("q$index", "a$index")),
                    updatedAt = 1000L + index,
                    createdAt = 1000L + index,
                )
                File(directory, "conversations/${conversation.id}.json").apply { parentFile!!.mkdirs(); writeText(encodeConversation(conversation)) }
            }
            val broken = File(folder, "broken.json")
            broken.writeText("not json")
            val loaded = history.load()
            assertEquals(53, loaded.conversations.size)
            assertEquals("conversation-52", loaded.conversations.first().id)
            assertEquals("conversation-0", loaded.conversations.last().id)
            assertTrue(broken.exists())
            assertTrue(loaded.problems.isNotEmpty())
        } finally {
            directory.deleteRecursively()
        }
    }

    @Test
    fun validatedConfigRejectsUnsupportedProvidersAndBadAddresses() {
        val normalized = validatedAssistantConfig(
            FfiAssistantConfig(
                FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                " https://example.com/v1 ",
                " model-a ",
                command = null,
                viaOrca = false,
            ),
            requireModel = true,
        )
        assertEquals("https://example.com/v1", normalized.baseUrl)
        assertEquals("model-a", normalized.model)
        assertEquals(FfiAssistantProvider.OPEN_AI_COMPATIBLE, normalized.provider)
        assertNull(normalized.command)
        assertFalse(normalized.viaOrca)

        fun problem(config: FfiAssistantConfig, requireModel: Boolean = true): AssistantSettingsProblem? = try {
            validatedAssistantConfig(config, requireModel)
            null
        } catch (error: AssistantSettingsException) {
            error.problem
        }

        assertEquals(
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER,
            problem(FfiAssistantConfig(FfiAssistantProvider.CODEX, "https://example.com/v1", "m")),
        )
        assertEquals(
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER,
            problem(
                FfiAssistantConfig(
                    FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                    "https://example.com/v1",
                    "m",
                    command = FfiAssistantCommand("x", "y", emptyList()),
                ),
            ),
        )
        assertEquals(
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER,
            problem(
                FfiAssistantConfig(
                    FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                    "https://example.com/v1",
                    "m",
                    viaOrca = true,
                ),
            ),
        )
        assertEquals(
            AssistantSettingsProblem.NO_MODEL,
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", "  ")),
        )
        assertNull(
            problem(
                FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", ""),
                requireModel = false,
            ),
        )
        assertEquals(
            AssistantSettingsProblem.HTTPS_REQUIRED,
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "http://example.com/v1", "m")),
        )
        assertEquals(
            AssistantSettingsProblem.ADDRESS_INVALID,
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://user@example.com/v1", "m")),
        )
        assertNull(
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "http://localhost:11434/v1", "m")),
        )
    }

    @Test
    fun detailSanitizerRedactsSecretsAndControls() {
        val clean = sanitizeDetail("Failed with key sk-secret12345 and Bearer abc.def\n\u0007", "sk-secret12345")
        assertNotNull(clean)
        assertFalse(clean!!.contains("sk-secret12345"))
        assertFalse(clean.contains("abc.def"))
        assertFalse(clean.contains("\u0007"))
    }

    @Test
    fun conversationClearsDraftOnAnswerAndForgetsDismissedEdit() {
        val conversation = AssistantConversation(id = "conversation-9", draft = "prompt", selection = "quote")
        conversation.filing = true
        conversation.submitted()
        conversation.answered(
            exchange("prompt", "answer", editIds = listOf("edit-1")),
        )
        assertEquals(1, conversation.exchanges.size)
        assertEquals("", conversation.draft)
        assertNull(conversation.selection)
        assertFalse(conversation.filing)
        assertTrue(conversation.forgetEdit("edit-1"))
        assertTrue(conversation.exchanges.single().editIds.isEmpty())
        assertFalse(conversation.forgetEdit("edit-1"))
    }

    @Test
    fun keyChoiceNeverPrintsTheSecret() {
        val choice = KeyChoice.Replace("sk-secret-value")
        assertFalse(choice.toString().contains("sk-secret-value"))
        assertEquals("Keep", KeyChoice.Keep.toString())
        assertEquals("Remove", KeyChoice.Remove.toString())
    }

    private val dummyConfig = FfiAssistantConfig(
        FfiAssistantProvider.OPEN_AI_COMPATIBLE,
        "https://api.openai.com/v1",
        "model-a",
    )

    private fun sentFor(
        conversation: AssistantConversation,
        allowEdits: Boolean,
        proposeOnly: Boolean,
    ): Sent = Sent(
        prompt = "next",
        scope = FfiAssistantScope.PROVIDED,
        events = emptyList(),
        localDate = "2026-12-28",
        pageId = null,
        addedPageIds = emptyList(),
        selection = null,
        accountGeneration = 0uL, replyTo = null, replyPrompt = null,
        allowEdits = allowEdits,
        proposeOnly = proposeOnly,
        conversationId = conversation.id,
        replaceLast = false,
        filing = false,
        editMode = conversation.editMode,
        config = dummyConfig,
        identity = conversation.who,
        quoteFingerprint = null,
        calendarIncluded = false,
        pageIncluded = false,
        pageOrigin = conversation.pageOrigin,
        controls = conversation.controlState(),
        generation = 0uL,
        calendarGeneration = null,
    )

    private fun Sent.copyForTest(scope: FfiAssistantScope): Sent = Sent(
        prompt = prompt,
        scope = scope,
        events = events,
        localDate = localDate,
        pageId = pageId,
        addedPageIds = addedPageIds,
        selection = selection,
        accountGeneration = accountGeneration, replyTo = replyTo, replyPrompt = replyPrompt,
        allowEdits = allowEdits,
        proposeOnly = proposeOnly,
        conversationId = conversationId,
        replaceLast = replaceLast,
        filing = filing,
        editMode = editMode,
        config = config,
        identity = identity,
        quoteFingerprint = quoteFingerprint,
        calendarIncluded = calendarIncluded,
        pageIncluded = pageIncluded,
        pageOrigin = pageOrigin,
        controls = controls,
        generation = generation,
        calendarGeneration = calendarGeneration,
    )
}

private fun encodeConversation(conversation: AssistantConversation, at: Long = conversation.timestamp): String {
    val json = JSONObject()
    json.put("version", 1)
    json.put("id", conversation.id)
    json.put("at", at)
    json.put("who", conversation.who)
    json.put("model", conversation.model)
    json.put("pageOrigin", conversation.pageOrigin)
    json.put("createdAt", conversation.createdAt)
    json.put("savedPageId", conversation.savedPageId ?: JSONObject.NULL)
    json.put("savedCount", conversation.savedCount)
    val exchanges = JSONArray()
    for (exchange in conversation.exchanges) {
        exchanges.put(exchangeToJson(exchange))
    }
    json.put("exchanges", exchanges)
    return json.toString()
}

private fun exchangeToJson(exchange: AssistantExchange): JSONObject {
    val json = JSONObject()
    json.put("id", exchange.id)
    json.put("prompt", exchange.prompt)
    json.put("answer", exchange.answer)
    json.put("atMs", exchange.atMs)
    val context = exchange.context
    json.put("scope", context.scope?.name ?: JSONObject.NULL)
    json.put("pageId", context.pageId ?: JSONObject.NULL)
    json.put("addedPageIds", JSONArray(context.addedPageIds))
    json.put("quoteFingerprint", context.quoteFingerprint ?: JSONObject.NULL)
    json.put("calendar", context.calendar)
    json.put("editIds", JSONArray(exchange.editIds))
    json.put("notices", JSONArray(exchange.notices))
    json.put("lookups", JSONArray(exchange.lookups))
    val pages = JSONArray()
    for (page in exchange.pages) {
        pages.put(
            JSONObject()
                .put("id", page.id)
                .put("title", page.title)
                .put("icon", page.icon ?: JSONObject.NULL)
                .put("path", JSONArray(page.path))
                .put("updatedAt", page.updatedAt),
        )
    }
    json.put("pages", pages)
    val drafts = JSONArray()
    for (draft in exchange.drafts) {
        drafts.put(
            JSONObject()
                .put("title", draft.title)
                .put("start", draft.start)
                .put("end", draft.end)
                .put("calendar", draft.calendar),
        )
    }
    json.put("drafts", drafts)
    json.put("plainText", false)
    json.put("allowEdits", exchange.allowEdits)
    json.put("uncertain", exchange.uncertain)
    json.put("filing", exchange.filing)
    return json
}
