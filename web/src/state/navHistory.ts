/** 浏览器式导航栈：新分支会截断 forward，不做不可恢复的覆盖。 */
export class NavHistory<T> {
  private past: T[] = [];
  private future: T[] = [];

  constructor(
    private current: T,
    private equals: (left: T, right: T) => boolean = Object.is,
  ) {}

  get value(): T {
    return this.current;
  }

  get canBack(): boolean {
    return this.past.length > 0;
  }

  get canForward(): boolean {
    return this.future.length > 0;
  }

  push(next: T): T {
    if (this.equals(this.current, next)) return this.current;
    this.past.push(this.current);
    this.current = next;
    this.future = [];
    return this.current;
  }

  back(): T {
    const previous = this.past.pop();
    if (previous === undefined) return this.current;
    this.future.push(this.current);
    this.current = previous;
    return this.current;
  }

  forward(): T {
    const next = this.future.pop();
    if (next === undefined) return this.current;
    this.past.push(this.current);
    this.current = next;
    return this.current;
  }
}
