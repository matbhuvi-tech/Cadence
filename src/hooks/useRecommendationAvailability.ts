import { useCallback, useEffect, useState } from 'react'
import {
  RECOMMENDATION_HOST_CHANGED_EVENT,
  postRecommendationService,
  readRecommendationHost,
} from '../services/recommendationSettings'

export type RecommendationPairStatus = 'unconfigured' | 'checking' | 'paired' | 'unavailable'

export interface RecommendationAvailability {
  paired: boolean
  voiceAvailable: boolean
  llmAvailable: boolean
  host: string
  library: string | null
  status: RecommendationPairStatus
  recheck: () => void
}

interface UseRecommendationAvailabilityParams {
  enabled: boolean
  coreLibraryId?: string | null
}

/**
 * Strictly event-driven pairing check against the Recommendation Engine (`POST /v1/pair`).
 * Zero polling timers: runs only when `enabled` / `coreLibraryId` changes, when the user
 * saves or clears the Recommendation Engine host, or when `recheck()` is invoked manually.
 */
export function useRecommendationAvailability({
  enabled,
  coreLibraryId = null,
}: UseRecommendationAvailabilityParams): RecommendationAvailability {
  const [host, setHost] = useState<string>(() => readRecommendationHost())
  const [version, setVersion] = useState(0)
  const [state, setState] = useState<{
    paired: boolean
    voiceAvailable: boolean
    llmAvailable: boolean
    library: string | null
    status: RecommendationPairStatus
  }>(() => ({
    paired: false,
    voiceAvailable: false,
    llmAvailable: false,
    library: null,
    status: readRecommendationHost() ? 'checking' : 'unconfigured',
  }))

  const recheck = useCallback(() => {
    setHost(readRecommendationHost())
    setVersion((v) => v + 1)
  }, [])

  useEffect(() => {
    if (typeof window === 'undefined') return
    const onHostChanged = () => {
      setHost(readRecommendationHost())
      setVersion((v) => v + 1)
    }
    window.addEventListener(RECOMMENDATION_HOST_CHANGED_EVENT, onHostChanged)
    return () => window.removeEventListener(RECOMMENDATION_HOST_CHANGED_EVENT, onHostChanged)
  }, [])

  useEffect(() => {
    if (!enabled || !host) {
      setState({
        paired: false,
        voiceAvailable: false,
        llmAvailable: false,
        library: null,
        status: 'unconfigured',
      })
      return
    }

    const controller = new AbortController()
    let active = true
    setState((prev) => ({
      ...prev,
      paired: false,
      status: 'checking',
    }))

    postRecommendationService<{ library?: unknown; voice?: unknown; llm?: unknown }>(host, 'pair', {
      signal: controller.signal,
    })
      .then((data) => {
        if (!active) return
        const lib = typeof data?.library === 'string' && data.library.trim() ? data.library.trim() : null
        if (!lib) {
          setState({
            paired: false,
            voiceAvailable: false,
            llmAvailable: false,
            library: null,
            status: 'unavailable',
          })
          return
        }
        setState({
          paired: true,
          voiceAvailable: Boolean(data.voice),
          llmAvailable: Boolean(data.llm),
          library: lib,
          status: 'paired',
        })
      })
      .catch(() => {
        if (!active) return
        setState({
          paired: false,
          voiceAvailable: false,
          llmAvailable: false,
          library: null,
          status: 'unavailable',
        })
      })

    return () => {
      active = false
      controller.abort()
    }
  }, [enabled, host, coreLibraryId, version])

  return {
    ...state,
    host,
    recheck,
  }
}
