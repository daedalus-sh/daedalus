import { Component, createRef, type ReactNode } from 'react'

/**
 * Room for a notice above the page: when one comes or goes, what is being read
 * stays where it is. Measured around the change, since some browsers hold the
 * place themselves and some do not.
 */
export class Held extends Component<{ children: ReactNode }> {
  private readonly box = createRef<HTMLDivElement>()

  /** Where the page begins, below every notice. */
  private top(): number | null {
    let el = this.box.current?.nextElementSibling
    while (el?.hasAttribute('data-held')) el = el.nextElementSibling
    return el?.getBoundingClientRect().top ?? null
  }

  override getSnapshotBeforeUpdate(): number | null {
    return window.scrollY === 0 ? null : this.top()
  }

  override componentDidUpdate(_: unknown, __: unknown, was: number | null) {
    const top = was === null ? null : this.top()
    if (was !== null && top !== null && top !== was)
      window.scrollBy({ top: top - was, behavior: 'instant' })
  }

  override render() {
    return (
      <div ref={this.box} data-held="" className="contents">
        {this.props.children}
      </div>
    )
  }
}

/** On a phone, a place's own page has Search and the account over its top: a notice begins below. */
export const UNDER_TOP = 'max-rail:mt-10 max-rail:[[data-phone-bar]+*_&]:mt-0'
